//! Headless assistant provisioning. No sign-in is copied (#1259): a refresh token works on one
//! machine only, so a copy would end the sign-in of this computer or of the worker. Worker
//! machines use this computer's sign-in at run time instead (`agent::login_transfer`).
use crate::{
    orchestration::dispatch::satellite::{Link, sha256_hex, ssh_exec_args},
    remote_machine::Agent,
    satellite_host::{HostError, HostErrorKind, Tools},
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use zeroize::Zeroizing;

const LIMIT: usize = 256 * 1024;
pub const PAYLOAD_LIMIT: usize = 64 * 1024 * 1024;
const MANAGED_HEADER: &str = "#!/bin/sh\n# Managed by Gitoodo\n";
fn fail(message: impl Into<String>) -> HostError {
    HostError::new(HostErrorKind::CommandFailed, message)
}
fn home() -> Result<PathBuf, HostError> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| fail("Home directory unavailable"))
}

// Deliberately no Debug: this type must never enter diagnostic output.
#[derive(Serialize, Deserialize)]
pub struct Login {
    agent: Agent,
    credential: String,
}
impl Drop for Login {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.credential.zeroize();
    }
}

fn codex_account(dir: &Path) -> String {
    let canonical = dir.canonicalize().unwrap_or_else(|_| dir.to_owned());
    format!(
        "cli|{}",
        &sha256_hex(canonical.to_string_lossy().as_bytes())[..16]
    )
}
fn vault_key(agent: Agent) -> Result<(&'static str, String), HostError> {
    Ok(match agent {
        Agent::Claude => (
            "Claude Code-credentials",
            std::env::var("USER").map_err(|_| fail("Login user unavailable"))?,
        ),
        Agent::Codex => (
            "Codex Auth",
            codex_account(
                &std::env::var_os("CODEX_HOME")
                    .map(PathBuf::from)
                    .unwrap_or(home()?.join(".codex")),
            ),
        ),
        Agent::Gemini => ("gemini-cli-oauth", "main-account".to_owned()),
        Agent::Antigravity => ("gemini", "antigravity".to_owned()),
        Agent::OpenCode | Agent::Pi | Agent::Acp => {
            return Err(fail("This agent keeps no sign-in in the keychain"));
        }
    })
}
#[cfg(target_os = "macos")]
fn read_vault(service: &str, account: &str) -> Option<String> {
    let bytes =
        Zeroizing::new(security_framework::passwords::get_generic_password(service, account).ok()?);
    String::from_utf8(bytes.to_vec()).ok()
}
#[cfg(not(target_os = "macos"))]
fn read_vault(service: &str, account: &str) -> Option<String> {
    keyring::Entry::new(service, account)
        .ok()?
        .get_password()
        .ok()
}
/// Whether `raw` (the agent's stored login on this computer) is a subscription sign-in: an
/// access token, no API key alone. Only the answer leaves this function.
fn has_login(agent: Agent, raw: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return false;
    };
    let text = |v: &serde_json::Value| v.as_str().is_some_and(|s| !s.is_empty());
    match agent {
        Agent::Claude => text(&value["claudeAiOauth"]["accessToken"]),
        Agent::Codex => text(&value["tokens"]["access_token"]),
        Agent::Gemini | Agent::Antigravity | Agent::OpenCode | Agent::Pi | Agent::Acp => false,
    }
}
/// Whether this computer is signed in to `agent` with a subscription (keychain or login file).
fn local_login(agent: Agent) -> bool {
    if agent == Agent::Antigravity {
        // Read the way Antigravity reads it (its keyring item, through the system tool).
        return crate::agent::login_transfer::antigravity_grant().is_ok();
    }
    if !matches!(agent, Agent::Claude | Agent::Codex) {
        return false;
    }
    let Ok((service, account)) = vault_key(agent) else {
        return false;
    };
    read_vault(service, &account)
        .or_else(|| {
            let path = login_file(agent)?;
            if std::fs::metadata(&path).ok()?.len() > LIMIT as u64 {
                return None;
            }
            std::fs::read_to_string(path).ok()
        })
        .map(Zeroizing::new)
        .is_some_and(|raw| has_login(agent, &raw))
}

/// Where the assistant keeps its login in a file (Claude and Codex outside the macOS keychain).
fn login_file(agent: Agent) -> Option<PathBuf> {
    Some(match agent {
        Agent::Claude => home().ok()?.join(".claude/.credentials.json"),
        Agent::Codex => std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or(home().ok()?.join(".codex"))
            .join("auth.json"),
        Agent::Gemini => home().ok()?.join(".gemini/oauth_creds.json"),
        Agent::OpenCode => home().ok()?.join(".local/share/opencode/auth.json"),
        Agent::Pi => home().ok()?.join(".pi/agent/auth.json"),
        // Antigravity keeps its login in the system keyring.
        Agent::Antigravity | Agent::Acp => return None,
    })
}

/// Whether this computer has a subscription sign-in of `agent` its worker machines can use.
/// Only availability leaves this function; credential values are discarded.
#[must_use]
pub fn has_subscription(agent: Agent) -> bool {
    local_login(agent)
}

/// Reject destinations the setup cannot handle before copying the satellite: macOS, Windows and
/// Linux on x64 or ARM64 are supported.
pub fn validate_destination(system: &str, agents: &[Agent]) -> Result<(), HostError> {
    let mut words = system.split_whitespace();
    let os = words.next().unwrap_or_default();
    let arch = words.next().unwrap_or_default();
    let known_os = matches!(os, "Darwin" | "Windows" | "Linux");
    let known_arch = matches!(arch, "arm64" | "aarch64" | "x86_64" | "amd64" | "AMD64");
    if !agents.is_empty() && !(known_os && known_arch) {
        return Err(fail(format!(
            "Automatic assistant installation supports macOS, Windows and Linux on x64 or ARM64; this computer reports \"{}\". Turn off the assistants to install only the satellite.",
            system.chars().take(60).collect::<String>()
        )));
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub struct Skill {
    name: String,
    files: Vec<SkillFile>,
}
#[derive(Serialize, Deserialize)]
struct SkillFile {
    name: String,
    content: String,
    executable: bool,
}
impl Skill {
    #[must_use]
    pub fn from_package(package: &crate::skill_package::Package<'_>) -> Self {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        Self {
            name: package.name.into(),
            files: package
                .files
                .iter()
                .map(|file| SkillFile {
                    name: file.name.into(),
                    content: STANDARD.encode(file.content),
                    executable: file.executable,
                })
                .collect(),
        }
    }
    fn decoded(&self) -> Result<Vec<(String, Vec<u8>, bool)>, HostError> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        self.files
            .iter()
            .map(|file| {
                STANDARD
                    .decode(&file.content)
                    .map(|bytes| (file.name.clone(), bytes, file.executable))
                    .map_err(|_| fail("Invalid skill content"))
            })
            .collect()
    }
}

/// Installs a skill unless the folder holds the user's own version, which always stays. A link
/// an earlier Gitoodo made from Claude Code's folder to the shared copy becomes a real copy.
pub fn place_skill(dir: &Path, name: &str, files: &[(String, Vec<u8>, bool)]) -> Outcome {
    let files: Vec<_> = files
        .iter()
        .map(|(file, content, executable)| crate::skill_package::File {
            name: file,
            content,
            executable: *executable,
        })
        .collect();
    let package = crate::skill_package::Package {
        name,
        files: &files,
    };
    crate::skill_package::unlink_shared(dir, name);
    match crate::skill_package::status(dir, &package) {
        Ok(status)
            if status.state != crate::skill_package::State::Missing
                && status.state != crate::skill_package::State::Current
                && !status.managed =>
        {
            return Outcome::Kept;
        }
        Ok(_) => {}
        Err(_) => return Outcome::Failed,
    }
    match crate::skill_package::install(dir, &package) {
        Ok(()) => Outcome::Ready,
        Err(_) => Outcome::Failed,
    }
}

#[derive(Serialize, Deserialize)]
struct Setup {
    /// The assistants enabled for this computer; skills go to each one's skill folder.
    agents: Vec<Agent>,
    /// Sign-ins an older main computer sends to copy (#1259: none any more); a worker drops
    /// them unread, so no refresh token is stored twice.
    #[serde(default)]
    logins: Vec<Login>,
    skills: Vec<Skill>,
    /// Install or update Agent Desktop (desktop control) and its version-matched skills.
    desktop: bool,
}

/// How one part of the setup ended on the worker computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Installed or updated by this run and verified.
    Ready,
    /// Already working there (or the user's own version), left untouched.
    Kept,
    /// Installed, but the person must sign in once on that computer.
    NeedsLogin,
    /// Installed, but the operating system still needs the person's approval.
    NeedsPermission,
    Failed,
}

/// One part of the report: an assistant (`claude`, `codex`, `gemini`), `skills` or `desktop`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub outcome: Outcome,
    /// A fixed, token-free explanation (never process output beyond npm error codes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// What the worker computer reports after setup.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub parts: Vec<Part>,
    #[serde(default)]
    pub desktop_version: Option<String>,
    /// Agent Desktop's permission states as the worker's own processes see them.
    #[serde(default)]
    pub permissions: Vec<crate::agent_desktop::Permission>,
}

impl Report {
    fn add(&mut self, name: &str, outcome: Outcome, detail: Option<String>) {
        self.parts.push(Part {
            name: name.to_owned(),
            outcome,
            detail,
        });
    }
    /// Whether every part works without anything left to do.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.parts
            .iter()
            .all(|p| matches!(p.outcome, Outcome::Ready | Outcome::Kept))
    }
    /// One readable line per part that still needs something, for the app's message.
    #[must_use]
    pub fn summary(&self) -> String {
        self.parts
            .iter()
            .filter(|p| !matches!(p.outcome, Outcome::Ready | Outcome::Kept))
            .map(|p| {
                let name = match p.name.as_str() {
                    "claude" => "Claude Code",
                    "codex" => "Codex",
                    "gemini" => "Gemini CLI",
                    "desktop" => "Agent Desktop",
                    "skills" => "Skills",
                    other => other,
                };
                format!(
                    "{name}: {}",
                    p.detail.as_deref().unwrap_or(match p.outcome {
                        Outcome::NeedsLogin => "sign in once on that computer",
                        Outcome::NeedsPermission => "approve the permission on that computer",
                        _ => "setup failed",
                    })
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The single JSON line `gitoodo worker-setup --stdio` prints.
#[derive(Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
}

/// A failure that stops the whole setup, with the step it happened in.
#[derive(Debug)]
pub struct StageError {
    pub stage: &'static str,
    pub error: HostError,
}
impl StageError {
    /// The request could not be read from stdin.
    #[must_use]
    pub fn input() -> Self {
        Self {
            stage: "request",
            error: fail("Cannot read the setup request"),
        }
    }
    /// The setup could not be moved into the desktop session (macOS over SSH).
    #[must_use]
    pub fn session(reason: &str) -> Self {
        Self {
            stage: "session",
            error: fail(format!(
                "{reason}; sign in on that computer and keep it unlocked during setup"
            )),
        }
    }
}
trait AtStage<T> {
    fn at(self, stage: &'static str) -> Result<T, StageError>;
}
impl<T> AtStage<T> for Result<T, HostError> {
    fn at(self, stage: &'static str) -> Result<T, StageError> {
        self.map_err(|error| StageError { stage, error })
    }
}

/// The reply line for a finished run (`Ok`) or a stopped one (`Err`).
#[must_use]
pub fn reply_line(result: &Result<Report, StageError>) -> String {
    let reply = match result {
        Ok(report) => Reply {
            ok: true,
            stage: None,
            message: None,
            report: Some(report.clone()),
        },
        Err(stop) => Reply {
            ok: false,
            stage: Some(stop.stage.to_owned()),
            message: Some(stop.error.message.clone()),
            report: None,
        },
    };
    serde_json::to_string(&reply).unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Prepared credentials remain in memory and are never returned to the UI.
pub struct Prepared(Zeroizing<Vec<u8>>);

/// Collects the bundled skills for `agents`. No sign-in travels (#1259): worker machines use
/// this computer's at run time. Nothing on the remote computer changes here.
pub fn prepare(agents: &[Agent], skills: Vec<Skill>) -> Result<Prepared, HostError> {
    let logins = Vec::new();
    let payload = Zeroizing::new(
        serde_json::to_vec(&Setup {
            agents: agents.to_vec(),
            logins,
            skills,
            desktop: true,
        })
        .map_err(|_| fail("Cannot prepare remote setup"))?,
    );
    if payload.len() > PAYLOAD_LIMIT {
        return Err(fail("Subscription payload exceeds size limit"));
    }
    Ok(Prepared(payload))
}

/// Runs the setup on the worker computer: the payload travels only through the encrypted SSH
/// stdin, the reply is one bounded JSON line without credential values.
pub async fn provision(
    tools: &Tools,
    link: &Link,
    prepared: Prepared,
) -> Result<Report, HostError> {
    use tokio::io::AsyncReadExt;
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let payload = prepared.0;
    let command = if link.shell.is_windows() {
        // The login folder is the working directory in cmd and PowerShell alike.
        ".local\\bin\\gitoodo.exe worker-setup --stdio"
    } else {
        "exec \"$HOME/.local/bin/gitoodo\" worker-setup --stdio"
    };
    let mut child = tokio::process::Command::new(&tools.ssh)
        .args(ssh_exec_args(link, command))
        .envs(link.env())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| fail("Cannot start secure remote setup"))?;
    let (status, output) = tokio::time::timeout(Duration::from_secs(1500), async {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| fail("Remote setup input unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| fail("Remote setup output unavailable"))?;
        let reader = tokio::spawn(async move {
            let mut out = Vec::new();
            let _ = stdout.take(LIMIT as u64).read_to_end(&mut out).await;
            out
        });
        stdin
            .write_all(&payload)
            .await
            .map_err(|_| fail("Remote setup connection closed"))?;
        drop(stdin);
        let status = child
            .wait()
            .await
            .map_err(|_| fail("Remote setup connection failed"))?;
        Ok::<_, HostError>((status, reader.await.unwrap_or_default()))
    })
    .await
    .map_err(|_| fail("Setup timed out after 25 minutes; check the computer's network, then press Install again"))??;
    parse_reply(&output, status.code())
}

/// Reads the worker's reply; `code` is the exit status for the message when no reply came.
pub fn parse_reply(output: &[u8], code: Option<i32>) -> Result<Report, HostError> {
    let reply = String::from_utf8_lossy(output)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Reply>(line.trim()).ok());
    match reply {
        Some(Reply {
            ok: true,
            report: Some(report),
            ..
        }) => Ok(report),
        Some(Reply { stage, message, .. }) => Err(fail(format!(
            "Setup stopped at step \"{}\": {}",
            stage.as_deref().unwrap_or("unknown"),
            message.as_deref().unwrap_or("no reason given")
        ))),
        None => Err(fail(match code {
            Some(127) | Some(9009) => {
                "Gitoodo is not installed in ~/.local/bin on that computer; press Install again"
                    .to_owned()
            }
            Some(code) => format!(
                "The setup on that computer ended without a result (exit code {code}); update Gitoodo there and press Install again"
            ),
            None => {
                "The connection to that computer ended during setup; press Install again".to_owned()
            }
        })),
    }
}

/// Asks Agent Desktop on the worker computer for its permission state; with `request` (macOS)
/// it first asks the system there for the missing grants (its own dialogs, for the program the
/// workers there run under) and, when one is still missing, opens System Settings there with
/// the on-screen guide. The decision always stays with the person at that computer.
pub async fn remote_permissions(
    tools: &Tools,
    link: &Link,
    request: bool,
) -> Result<Vec<crate::agent_desktop::Permission>, HostError> {
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let gitoodo = if link.shell.is_windows() {
        ".local\\bin\\gitoodo.exe"
    } else {
        "\"$HOME/.local/bin/gitoodo\""
    };
    // Windows has no grants: `status` through the bridge into the desktop session tells whether
    // someone is signed in there, as the machine's own check does.
    let args = if request && !link.shell.is_windows() {
        "permissions --request"
    } else {
        "status"
    };
    let output = tokio::time::timeout(
        Duration::from_secs(if request { 180 } else { 60 }),
        tokio::process::Command::new(&tools.ssh)
            .args(ssh_exec_args(link, &format!("{gitoodo} desktop {args}")))
            .envs(link.env())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| fail("The computer did not answer in time"))?
    .map_err(|_| fail("Cannot reach the computer"))?;
    if output.status.code() == Some(127) {
        return Err(fail(
            "Agent Desktop is not installed there yet; press Install for this computer",
        ));
    }
    if link.shell.is_windows() {
        return windows_session(output.status.code(), &output.stdout);
    }
    let reply = if request {
        // The guide's reply may describe the guide only; ask once more for the states.
        let again = tokio::time::timeout(
            Duration::from_secs(60),
            tokio::process::Command::new(&tools.ssh)
                .args(ssh_exec_args(link, &format!("{gitoodo} desktop status")))
                .envs(link.env())
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| fail("The computer did not answer in time"))?
        .map_err(|_| fail("Cannot reach the computer"))?;
        let still_missing = crate::agent_desktop::parse_permissions(&again.stdout)
            .is_some_and(|all| all.iter().any(crate::agent_desktop::blocking));
        if still_missing {
            // The switch is the person's: show them the place in System Settings there.
            let _ = tokio::time::timeout(
                Duration::from_secs(60),
                tokio::process::Command::new(&tools.ssh)
                    .args(ssh_exec_args(
                        link,
                        &format!("{gitoodo} desktop permissions --guide"),
                    ))
                    .envs(link.env())
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .status(),
            )
            .await;
        }
        again.stdout
    } else {
        output.stdout
    };
    crate::agent_desktop::parse_permissions(&reply)
        .ok_or_else(|| fail("Agent Desktop gave no permission state"))
}

/// Exit code of the bridge when no interactive session answered in time (`agent_desktop::BRIDGE`).
const NO_SESSION_EXIT: i32 = crate::desktop_session::NO_SESSION_EXIT;
/// Exit code of `gitoodo desktop` there when the signed-in session starts no programs even after
/// its own repair (`desktop_session`).
const STUCK_EXIT: i32 = crate::desktop_session::STUCK_EXIT;
/// Exit code of `ssh` itself when it could not connect or the connection broke.
const SSH_FAILED_EXIT: i32 = 255;

/// The session state of a Windows worker computer from `gitoodo desktop status` there, which
/// checks and repairs the session first (`desktop_session`): `interactive_session` is missing
/// when nobody is signed in or the session is locked, `session_stuck` when a signed-in session
/// starts no programs even after the repair. A connection that failed (the SSH server refusing
/// new logins, for one) or an Agent Desktop error says nothing about the session and must not
/// show as one (#1676).
fn windows_session(
    code: Option<i32>,
    stdout: &[u8],
) -> Result<Vec<crate::agent_desktop::Permission>, HostError> {
    if code == Some(STUCK_EXIT) {
        return Ok(crate::desktop_session::permissions(
            crate::desktop_session::Health::Stuck,
        ));
    }
    let state = match code {
        Some(NO_SESSION_EXIT) => "denied",
        Some(SSH_FAILED_EXIT) | None => return Err(fail("Cannot reach the computer")),
        // Agent Desktop answered from the desktop session: someone is signed in there, also
        // when the command itself reports a problem.
        _ if serde_json::from_slice::<serde_json::Value>(stdout).is_ok() => "granted",
        Some(code) => {
            return Err(fail(format!(
                "Agent Desktop gave no answer there (exit code {code}); update Gitoodo there and try again"
            )));
        }
    };
    Ok(vec![crate::agent_desktop::Permission {
        name: "interactive_session".to_owned(),
        state: state.to_owned(),
    }])
}

/// `gitoodo worker-check`: the `agent.*`, `version.*` and `login.*` lines of the machine check,
/// measured the way workers will run: each assistant's own status command (#995). The login is
/// `yes` or `no`, never a guess from a file, or `expired` when the agent's usage query says the
/// login behind a good status no longer works (#994).
pub async fn check_lines() -> String {
    let Ok(layout) = Layout::new() else {
        return String::new();
    };
    let mut lines = String::new();
    for agent in crate::remote_machine::Agent::ALL {
        let id = agent.id();
        let Some(program) = existing(agent, &layout) else {
            lines.push_str(&format!("agent.{id}=\nlogin.{id}=no\n"));
            continue;
        };
        let version = tokio::time::timeout(
            Duration::from_secs(20),
            tokio::process::Command::new(&program)
                .arg("--version")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
        .unwrap_or_default();
        let login = if !signed_in(agent, &program).await {
            "no"
        } else if login_dead(agent, &program).await {
            "expired"
        } else {
            "yes"
        };
        lines.push_str(&format!(
            "agent.{id}={}\nversion.{id}={version}\nlogin.{id}={login}\n",
            program.display()
        ));
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Mac,
    Windows,
    Linux,
}
const TARGET: Target = if cfg!(target_os = "macos") {
    Target::Mac
} else if cfg!(windows) {
    Target::Windows
} else {
    Target::Linux
};

/// Folders of the managed installation.
struct Layout {
    root: PathBuf,
    bin: PathBuf,
}
impl Layout {
    fn new() -> Result<Self, HostError> {
        let home = home()?;
        Ok(Self {
            root: [".local", "share", "gitoodo", "assistants"]
                .iter()
                .fold(home.clone(), |path, part| path.join(part)),
            bin: home.join(".local").join("bin"),
        })
    }
    /// Folder of `node`, `npm` and globally installed programs.
    fn programs(&self) -> PathBuf {
        if TARGET == Target::Windows {
            self.root.clone()
        } else {
            self.root.join("bin")
        }
    }
    fn program(&self, name: &str) -> PathBuf {
        let ext = match (TARGET, name) {
            (Target::Windows, "node") => ".exe",
            (Target::Windows, _) => ".cmd",
            _ => "",
        };
        self.programs().join(format!("{name}{ext}"))
    }
    fn launcher(&self, name: &str) -> PathBuf {
        self.bin.join(if TARGET == Target::Windows {
            format!("{name}.cmd")
        } else {
            name.to_owned()
        })
    }
    fn path_env(&self) -> std::ffi::OsString {
        let mut dirs = vec![self.programs()];
        if TARGET == Target::Windows {
            dirs.extend(
                std::env::var_os("PATH")
                    .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
                    .unwrap_or_default(),
            );
        } else {
            dirs.extend(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
        }
        std::env::join_paths(dirs).unwrap_or_default()
    }
}

/// The text that marks a launcher as Gitoodo's own (replaceable without a backup).
const MANAGED_MARK: &str = "Managed by Gitoodo";

fn launcher_text(agent_or_tool: &str, extra: &str) -> String {
    if TARGET == Target::Windows {
        format!(
            "@echo off\r\nrem {MANAGED_MARK}\r\nsetlocal\r\nset \"PATH=%USERPROFILE%\\.local\\share\\gitoodo\\assistants;%PATH%\"\r\ncall \"%USERPROFILE%\\.local\\share\\gitoodo\\assistants\\{agent_or_tool}.cmd\"{extra} %*\r\nexit /b %ERRORLEVEL%\r\n"
        )
    } else {
        format!(
            "{MANAGED_HEADER}export PATH=\"$HOME/.local/share/gitoodo/assistants/bin:$PATH\"\nexec \"$HOME/.local/share/gitoodo/assistants/bin/{agent_or_tool}\"{extra} \"$@\"\n"
        )
    }
}

fn desktop_launcher_text(native: &Path) -> String {
    if TARGET == Target::Windows {
        // Through Gitoodo, which moves commands from an SSH session into the desktop session.
        format!(
            "@echo off\r\nrem {MANAGED_MARK}\r\n\"%USERPROFILE%\\.local\\bin\\gitoodo.exe\" desktop %*\r\nexit /b %ERRORLEVEL%\r\n"
        )
    } else {
        // In a worker every command goes through `gitoodo desktop`, which takes the worker's
        // turn and checks the person at the desktop first; a worker never reaches the program
        // past it, also when a skill tells it to run `agent-desktop` itself. Outside a worker the
        // person's own commands run directly.
        format!(
            "{MANAGED_HEADER}if [ -n \"$GITOODO_WORK\" ] || [ -n \"$GITOODO_ISSUE\" ]; then\n  \
             {}[ -n \"$g\" ] || {{ echo 'agent-desktop: in a Gitoodo worker run it as `gitoodo desktop <command>`' >&2; exit 126; }}\n  \
             exec \"$g\" desktop \"$@\"\nfi\nexec \"{}\" \"$@\"\n",
            WORKER_GITOODO,
            native.display().to_string().replace('"', "")
        )
    }
}

/// Finds the `gitoodo` a worker runs (the installed copy first, then the PATH) into `$g`.
const WORKER_GITOODO: &str =
    "g=\"$HOME/.local/bin/gitoodo\"; [ -x \"$g\" ] || g=$(command -v gitoodo 2>/dev/null); ";

/// Status arguments that prove a working sign-in, not just an installed program.
async fn signed_in(agent: Agent, program: &Path) -> bool {
    let args: &[&str] = match agent {
        Agent::Claude => &["auth", "status"],
        Agent::Codex => &["login", "status"],
        Agent::Gemini => {
            return login_file(agent).is_some_and(|f| f.is_file());
        }
        Agent::Antigravity => {
            return matches!(
                crate::agent::login::antigravity_check(program).await,
                crate::agent::login::AntigravityLogin::Ready(_)
            );
        }
        // Local models need no login (#1821): installed is ready; a provider that wants one
        // shows it in the worker's first answer.
        Agent::OpenCode | Agent::Pi => return true,
        Agent::Acp => return false,
    };
    let Ok(Ok(output)) = tokio::time::timeout(
        Duration::from_secs(45),
        tokio::process::Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    else {
        return false;
    };
    let stdout = Zeroizing::new(output.stdout);
    // Codex prints its status on stderr; neither stream leaves this function.
    let stderr = Zeroizing::new(output.stderr);
    if !output.status.success() {
        return false;
    }
    match agent {
        Agent::Claude => serde_json::from_slice::<serde_json::Value>(&stdout)
            .ok()
            .and_then(|v| v.get("loggedIn").and_then(serde_json::Value::as_bool))
            .unwrap_or(false),
        _ => {
            String::from_utf8_lossy(&stdout).contains("Logged in")
                || String::from_utf8_lossy(&stderr).contains("Logged in")
        }
    }
}

/// Whether a login its status calls good no longer works (#994): Codex keeps saying "Logged in"
/// after its refresh token was revoked; only its usage query shows it. A query that merely fails
/// or times out proves nothing and leaves the login `yes`.
async fn login_dead(agent: Agent, program: &Path) -> bool {
    agent == Agent::Codex
        && matches!(
            crate::codex_usage::fetch(program).await,
            Err(crate::codex_usage::Error::SignedOut)
        )
}

/// The assistant already reachable the way workers find it (PATH, then the usual folders).
fn existing(agent: Agent, layout: &Layout) -> Option<PathBuf> {
    let mut dirs = vec![layout.bin.clone()];
    dirs.extend(crate::agent::detect::process_path_dirs());
    dirs.extend(crate::agent::detect::common_dirs(Some(&home().ok()?)));
    let name = match agent {
        Agent::Antigravity => "agy",
        _ => agent.id(),
    };
    if agent == Agent::Antigravity
        && let Some(dir) = antigravity_bin_dir()
    {
        dirs.push(dir);
    }
    crate::agent::detect::detect_program_in(name, &dirs)
}

/// Only npm's error code lines leave the worker (`npm error code ENOTFOUND`), never other output.
fn npm_reason(stderr: &[u8]) -> Option<String> {
    String::from_utf8_lossy(stderr).lines().find_map(|line| {
        let rest = line
            .strip_prefix("npm error code ")
            .or_else(|| line.strip_prefix("npm ERR! code "))?;
        let code = rest.trim();
        (!code.is_empty()
            && code.len() <= 40
            && code
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .then(|| code.to_owned())
    })
}

async fn npm_install(layout: &Layout, package: &str) -> Result<(), HostError> {
    let output = tokio::time::timeout(
        Duration::from_secs(600),
        tokio::process::Command::new(layout.program("npm"))
            .args(["install", "--global", "--no-fund", "--no-audit", "--prefix"])
            .arg(&layout.root)
            .arg(package)
            .env("PATH", layout.path_env())
            .env("npm_config_update_notifier", "false")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| fail("Package installation timed out after 10 minutes"))?
    .map_err(|_| fail("Cannot start the package installation"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(fail(match npm_reason(&output.stderr) {
        Some(code) => format!(
            "Package installation failed (npm {code}); check that the computer can reach registry.npmjs.org"
        ),
        None => "Package installation failed; check that the computer can reach registry.npmjs.org"
            .to_owned(),
    }))
}

/// Sets up one assistant: kept when already signed in, else installed and signed in with the
/// transferred login and verified with the same status command a person would use.
async fn assistant(
    agent: Agent,
    layout: &Layout,
    runtime: &mut Runtime,
) -> (Outcome, Option<String>) {
    if let Some(program) = existing(agent, layout)
        && signed_in(agent, &program).await
    {
        return (Outcome::Kept, None);
    }
    if agent == Agent::Antigravity {
        // Not an npm package: Google's own installer, the same a person runs. The sign-in comes
        // from the main computer when workers start (`agent::login_transfer`).
        return match install_antigravity().await {
            Ok(()) if existing(agent, layout).is_some() => (Outcome::Ready, None),
            Ok(()) => (
                Outcome::Failed,
                Some("Antigravity's installer finished, but `agy` was not found".to_owned()),
            ),
            Err(e) => (Outcome::Failed, Some(e.message)),
        };
    }
    if let Err(e) = runtime.ensure(&layout.root).await {
        return (Outcome::Failed, Some(e.message));
    }
    let package = match agent {
        Agent::Claude => "@anthropic-ai/claude-code@latest",
        Agent::Codex => "@openai/codex@latest",
        Agent::Gemini => "@google/gemini-cli@latest",
        Agent::OpenCode => "@opencode/cli@latest",
        Agent::Pi => "@earendil-works/pi-coding-agent@latest",
        Agent::Antigravity | Agent::Acp => {
            return (
                Outcome::Failed,
                Some("The ACP agent is not installed by Gitoodo".to_owned()),
            );
        }
    };
    if let Err(e) = npm_install(layout, package).await {
        return (Outcome::Failed, Some(e.message));
    }
    let extra = if agent == Agent::Codex {
        " -c cli_auth_credentials_store=file"
    } else {
        ""
    };
    let target = layout.launcher(agent.id());
    if let Err(e) = install_launcher(
        &layout.bin,
        &target,
        launcher_text(agent.id(), extra).as_bytes(),
    ) {
        return (Outcome::Failed, Some(e.message));
    }
    // Claude Code and Codex work with this computer's sign-in once workers start there
    // (#1259); Gemini CLI's sign-in is never transferred.
    if agent != Agent::Gemini || signed_in(agent, &target).await {
        (Outcome::Ready, None)
    } else {
        (Outcome::NeedsLogin, None)
    }
}

/// How many assistants one setup request may name: each agent a worker machine can run once.
const fn remote_machine_agents() -> usize {
    Agent::ALL.len()
}

/// Google's installer of the Antigravity CLI (the one its documentation names): a shell script
/// for macOS and Linux, a PowerShell script for Windows.
pub const ANTIGRAVITY_INSTALLER: &str = if cfg!(windows) {
    "https://antigravity.google/cli/install.ps1"
} else {
    "https://antigravity.google/cli/install.sh"
};

/// Where Antigravity's Windows installer puts `agy` (`%LOCALAPPDATA%\agy\bin`); macOS and
/// Linux use `~/.local/bin`, which is searched anyway.
fn antigravity_bin_dir() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    std::env::var_os("LOCALAPPDATA")
        .filter(|d| !d.is_empty())
        .map(|d| PathBuf::from(d).join("agy").join("bin"))
}

/// Installs the Antigravity CLI with Google's own installer ([`ANTIGRAVITY_INSTALLER`]),
/// downloaded here and run from a private temporary folder. Only a bounded reason leaves.
async fn install_antigravity() -> Result<(), HostError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|_| fail("Cannot initialize the Antigravity download"))?;
    let script = download(&client, ANTIGRAVITY_INSTALLER, 1024 * 1024)
        .await
        .map_err(|_| {
            fail(
                "Antigravity download failed; check that the computer can reach antigravity.google",
            )
        })?;
    let dir = tempfile::tempdir().map_err(|_| fail("Cannot stage Antigravity's installer"))?;
    let (file, mut command) = if cfg!(windows) {
        let file = dir.path().join("install.ps1");
        let mut command = tokio::process::Command::new("powershell.exe");
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&file);
        (file, command)
    } else {
        let file = dir.path().join("install.sh");
        let mut command = tokio::process::Command::new("bash");
        command.arg(&file);
        (file, command)
    };
    std::fs::write(&file, &script).map_err(|_| fail("Cannot stage Antigravity's installer"))?;
    let output = tokio::time::timeout(
        Duration::from_secs(600),
        command
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| fail("Antigravity's installer timed out after 10 minutes"))?
    .map_err(|_| fail("Cannot start Antigravity's installer"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(fail(format!(
            "Antigravity's installer failed (exit {})",
            output.status.code().unwrap_or(-1)
        )))
    }
}

/// The private Node runtime, downloaded once per setup run and only when a package is needed.
#[derive(Default)]
struct Runtime {
    ready: Option<Result<(), HostError>>,
}
impl Runtime {
    async fn ensure(&mut self, root: &Path) -> Result<(), HostError> {
        if self.ready.is_none() {
            self.ready = Some(bootstrap(root).await);
        }
        self.ready.clone().unwrap_or(Ok(()))
    }
}

/// Installs or updates Agent Desktop (latest) below the managed prefix with its launcher
/// `~/.local/bin/agent-desktop`, on a worker computer as on this one.
async fn install_desktop_with(
    layout: &Layout,
    runtime: &mut Runtime,
) -> Result<PathBuf, HostError> {
    runtime.ensure(&layout.root).await?;
    npm_install(layout, &format!("{}@latest", crate::agent_desktop::PACKAGE)).await?;
    let native = crate::agent_desktop::native(&layout.root)
        .ok_or_else(|| fail("Agent Desktop has no executable for this system"))?;
    let launcher = layout.launcher("agent-desktop");
    install_launcher(
        &layout.bin,
        &launcher,
        desktop_launcher_text(&native).as_bytes(),
    )?;
    Ok(native)
}

/// Installs or updates Agent Desktop on this computer (the app's "Install" and its automatic
/// updates); returns the native executable. One run at a time per computer.
///
/// # Errors
/// The runtime download, npm or the launcher failed; the message names what to check.
pub async fn install_desktop() -> Result<PathBuf, HostError> {
    let layout = Layout::new()?;
    std::fs::create_dir_all(&layout.bin).map_err(|_| fail("Cannot create ~/.local/bin"))?;
    std::fs::create_dir_all(&layout.root)
        .map_err(|_| fail("Cannot create the assistant folder"))?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(layout.root.join("setup.lock"))
        .map_err(|_| fail("Cannot lock the setup"))?;
    lock.try_lock()
        .map_err(|_| fail("Another setup is running on this computer; try again shortly"))?;
    install_desktop_with(&layout, &mut Runtime::default()).await
}

/// Copies Agent Desktop's version-matched skills into every folder of `dirs`; a folder holding
/// the user's own version stays. Returns the names of the skills that could not be written.
///
/// # Errors
/// Agent Desktop did not provide its skills.
pub async fn install_desktop_skills(
    native: &Path,
    dirs: &[PathBuf],
) -> Result<Vec<String>, HostError> {
    let copies = crate::agent_desktop::skills(native)
        .await
        .ok_or_else(|| fail("Agent Desktop did not provide its skills"))?;
    let mut failed = Vec::new();
    for copy in copies {
        let files: Vec<_> = copy
            .files
            .into_iter()
            .map(|(name, content)| (name, content, false))
            .collect();
        for dir in dirs {
            if place_skill(dir, &copy.name, &files) == Outcome::Failed
                && !failed.contains(&copy.name)
            {
                failed.push(copy.name.clone());
            }
        }
    }
    Ok(failed)
}

/// Installs Agent Desktop (latest), its launcher and its skills; reports the permission state.
async fn desktop(
    layout: &Layout,
    runtime: &mut Runtime,
    skill_dirs: &[PathBuf],
    report: &mut Report,
) {
    let native = match install_desktop_with(layout, runtime).await {
        Ok(native) => native,
        Err(e) => {
            report.add("desktop", Outcome::Failed, Some(e.message));
            return;
        }
    };
    report.desktop_version = crate::agent_desktop::version(&native).await;
    match install_desktop_skills(&native, skill_dirs).await {
        Ok(failed) => {
            for name in failed {
                report.add(
                    "skills",
                    Outcome::Failed,
                    Some(format!("cannot install the {name} skill")),
                );
            }
        }
        Err(e) => report.add("skills", Outcome::Failed, Some(e.message)),
    }
    let permissions = if TARGET == Target::Windows {
        // No grants on Windows, but the desktop must be reachable from the SSH session: the
        // session check repairs Gitoodo's own leftovers there before it names a missing step.
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let health = match crate::paths::state_dir() {
            Ok(state) => crate::desktop_session::check_here(&state, now),
            Err(_) => crate::desktop_session::check(&mut crate::desktop_session::Windows).health,
        };
        crate::desktop_session::permissions(health)
    } else {
        let Some(permissions) = crate::agent_desktop::local_permissions(&native).await else {
            report.add(
                "desktop",
                Outcome::Failed,
                Some("Agent Desktop gave no permission state".into()),
            );
            return;
        };
        permissions
    };
    let missing: Vec<_> = permissions
        .iter()
        .filter(|p| crate::agent_desktop::blocking(p))
        .map(|p| p.name.replace('_', " "))
        .collect();
    report.add(
        "desktop",
        if missing.is_empty() {
            Outcome::Ready
        } else {
            Outcome::NeedsPermission
        },
        (!missing.is_empty()).then(|| {
            if TARGET == Target::Windows && missing.iter().any(|m| m == "session stuck") {
                "the desktop check timed out after a retry; Gitoodo will check again".to_owned()
            } else if TARGET == Target::Windows {
                "sign in on that computer and keep the session unlocked so workers can reach the desktop".to_owned()
            } else {
                format!("needs {} on that computer; press \"Request permissions\" and confirm there", missing.join(" and "))
            }
        }),
    );
    report.permissions = permissions;
}

/// Test machines request only Agent Desktop. Older main computers can still send the
/// questions package with no assistants, in which case it has no installation destination.
fn valid_skills(agents: &[Agent], skills: &[Skill], desktop: bool) -> bool {
    match skills {
        [] => agents.is_empty() && desktop,
        [skill] => skill.name == "gitoodo-questions",
        _ => false,
    }
}

/// Internal CLI endpoint. Error messages contain no process output or credential values.
pub async fn receive(payload: &[u8]) -> Result<Report, StageError> {
    if payload.len() > PAYLOAD_LIMIT {
        return Err(fail("Setup request too large")).at("request");
    }
    let Setup {
        agents,
        logins,
        skills,
        desktop: with_desktop,
    } = serde_json::from_slice(payload)
        .map_err(|_| fail("Invalid setup request; update Gitoodo on both computers"))
        .at("request")?;
    if !valid_skills(&agents, &skills, with_desktop) {
        return Err(fail("Missing bundled worker skills")).at("request");
    }
    if agents.len() > remote_machine_agents() || logins.len() > 3 {
        return Err(fail("Too many assistants")).at("request");
    }
    for (index, agent) in agents.iter().enumerate() {
        if agents[..index].contains(agent) {
            return Err(fail("Duplicate assistant in setup request")).at("request");
        }
    }
    // An older main computer's copied sign-ins are dropped unread (wiped): a second machine
    // with the same refresh token would end one of the two sign-ins (#1259).
    drop(logins);
    let layout = Layout::new().at("prepare")?;
    std::fs::create_dir_all(&layout.bin)
        .map_err(|_| fail("Cannot create ~/.local/bin"))
        .at("prepare")?;
    std::fs::create_dir_all(&layout.root)
        .map_err(|_| fail("Cannot create the assistant folder"))
        .at("prepare")?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(layout.root.join("setup.lock"))
        .map_err(|_| fail("Cannot lock the setup"))
        .at("prepare")?;
    lock.try_lock()
        .map_err(|_| fail("A setup is already running on that computer; wait for it to finish"))
        .at("prepare")?;

    let mut report = Report::default();
    let home = home().at("prepare")?;
    let skill_dirs: Vec<PathBuf> = agents
        .iter()
        .map(|agent| {
            home.join(match agent {
                Agent::Claude => ".claude/skills",
                Agent::Codex => ".agents/skills",
                Agent::Gemini => ".gemini/skills",
                // Antigravity's global customizations (`~/.gemini/config/skills`).
                Agent::Antigravity => ".gemini/config/skills",
                // OpenCode reads the shared `.agents/skills` folder too; Pi has its own.
                Agent::OpenCode | Agent::Acp => ".agents/skills",
                Agent::Pi => ".pi/agent/skills",
            })
        })
        .collect();
    let mut skill_failed = false;
    for skill in &skills {
        let files = skill.decoded().at("skills")?;
        for dir in &skill_dirs {
            skill_failed |= place_skill(dir, &skill.name, &files) == Outcome::Failed;
        }
    }
    let mut runtime = Runtime::default();
    for agent in &agents {
        let (outcome, detail) = assistant(*agent, &layout, &mut runtime).await;
        report.add(agent.id(), outcome, detail);
    }
    if with_desktop {
        desktop(&layout, &mut runtime, &skill_dirs, &mut report).await;
    }
    if skill_failed {
        report.add(
            "skills",
            Outcome::Failed,
            Some("cannot install the Gitoodo skills".to_owned()),
        );
    }
    Ok(report)
}

fn install_launcher(bin: &Path, target: &Path, contents: &[u8]) -> Result<(), HostError> {
    use std::io::Write;
    let mut staged =
        tempfile::NamedTempFile::new_in(bin).map_err(|_| fail("Cannot stage launcher"))?;
    staged
        .write_all(contents)
        .map_err(|_| fail("Cannot write launcher"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o755))
            .map_err(|_| fail("Cannot enable launcher"))?;
    }
    staged
        .as_file()
        .sync_all()
        .map_err(|_| fail("Cannot save launcher"))?;
    // Keep the original in place until the replacement is fully staged. A hard
    // link also preserves symlinks and fails rather than replacing an old backup.
    let managed = |bytes: &[u8]| {
        bytes.starts_with(MANAGED_HEADER.as_bytes())
            || String::from_utf8_lossy(&bytes[..bytes.len().min(80)]).contains(MANAGED_MARK)
    };
    if target.symlink_metadata().is_ok() && !std::fs::read(target).is_ok_and(|old| managed(&old)) {
        let backup = target.with_file_name(format!(
            "{}.before-gitoodo",
            target
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| fail("Invalid launcher name"))?
        ));
        std::fs::hard_link(target, backup).map_err(|_| {
            fail(
                "Cannot keep the existing launcher; its backup already exists or cannot be created",
            )
        })?;
    }
    staged
        .persist(target)
        .map_err(|_| fail("Cannot activate launcher"))?;
    Ok(())
}

async fn download(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>, HostError> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| fail("Runtime download failed; check that the computer can reach nodejs.org"))?
        .error_for_status()
        .map_err(|_| {
            fail("Runtime download failed; check that the computer can reach nodejs.org")
        })?;
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(fail("Runtime download exceeds size limit"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| fail("Runtime download interrupted"))?
    {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(fail("Runtime download exceeds size limit"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The Node.js release the assistants and Agent Desktop run on (checked against its SHASUMS).
const NODE: &str = "22.23.5";

/// The Node archive for this computer.
fn node_archive() -> Result<String, HostError> {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => return Err(fail("Unsupported processor for the assistant runtime")),
    };
    Ok(match TARGET {
        Target::Mac => format!("node-v{NODE}-darwin-{arch}.tar.gz"),
        Target::Linux => format!("node-v{NODE}-linux-{arch}.tar.gz"),
        Target::Windows => format!("node-v{NODE}-win-{arch}.zip"),
    })
}

async fn bootstrap(root: &Path) -> Result<(), HostError> {
    let layout = Layout {
        root: root.to_owned(),
        bin: PathBuf::new(),
    };
    let complete = root.join(".runtime-complete");
    if std::fs::read_to_string(&complete).is_ok_and(|version| version.trim() == NODE)
        && layout.program("node").is_file()
        && layout.program("npm").is_file()
    {
        return Ok(());
    }
    let file = node_archive()?;
    let base = format!("https://nodejs.org/dist/v{NODE}");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|_| fail("Cannot initialize runtime download"))?;
    let checksums =
        String::from_utf8(download(&client, &format!("{base}/SHASUMS256.txt"), 64 * 1024).await?)
            .map_err(|_| fail("Runtime checksums unreadable"))?;
    let expected = checksums
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            (parts.next()? == file).then_some(hash)
        })
        .ok_or_else(|| fail("Runtime checksum missing"))?;
    let bytes = download(&client, &format!("{base}/{file}"), 150 * 1024 * 1024).await?;
    if sha256_hex(&bytes) != expected {
        return Err(fail("Runtime checksum mismatch"));
    }
    let temp = tempfile::tempdir().map_err(|_| fail("Cannot stage runtime"))?;
    let archive = temp.path().join(&file);
    std::fs::write(&archive, bytes).map_err(|_| fail("Cannot stage runtime"))?;
    std::fs::create_dir_all(root).map_err(|_| fail("Cannot create runtime directory"))?;
    let tar = match TARGET {
        Target::Windows => std::env::var_os("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32\\tar.exe"))
            .unwrap_or_else(|| PathBuf::from("tar.exe")),
        Target::Mac => PathBuf::from("/usr/bin/tar"),
        Target::Linux => PathBuf::from("tar"),
    };
    let status = tokio::time::timeout(
        Duration::from_secs(180),
        tokio::process::Command::new(tar)
            .arg(if TARGET == Target::Windows {
                "-xf"
            } else {
                "-xzf"
            })
            .arg(&archive)
            .arg("--strip-components=1")
            .arg("-C")
            .arg(root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .map_err(|_| fail("Runtime unpacking timed out"))?
    .map_err(|_| fail("Cannot unpack runtime"))?;
    if !status.success() || !layout.program("npm").is_file() {
        return Err(fail("Cannot unpack runtime"));
    }
    std::fs::write(complete, format!("{NODE}\n"))
        .map_err(|_| fail("Cannot mark runtime installation complete"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_session_is_missing_only_when_the_bridge_says_so() {
        let state = |code, out: &[u8]| {
            windows_session(code, out).map(|p| {
                assert_eq!(p.len(), 1);
                assert_eq!(p[0].name, "interactive_session");
                p[0].state.clone()
            })
        };
        let reply = br#"{"version":"2.6","ok":true,"command":"status","data":{}}"#;
        assert_eq!(state(Some(0), reply).unwrap(), "granted");
        // Agent Desktop answered from the desktop session, with a problem of its own.
        let problem = br#"{"version":"2.6","ok":false,"error":{"code":"X"}}"#;
        assert_eq!(state(Some(1), problem).unwrap(), "granted");
        // No session answered within the limit: signed out or locked.
        assert_eq!(state(Some(124), b"").unwrap(), "denied");
        // SSH refused or broke (MaxStartups, network): no statement about the session.
        assert!(state(Some(255), b"").is_err());
        assert!(state(None, b"").is_err());
        // Anything else without an answer is an error, not a missing session.
        assert!(state(Some(1), b"").is_err());
        // Signed in, but no program starts even after the repair there.
        let stuck = windows_session(Some(125), b"").unwrap();
        let missing: Vec<_> = stuck
            .iter()
            .filter(|p| crate::agent_desktop::blocking(p))
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(missing, ["session_stuck"]);
    }

    /// The `agent-desktop` launcher sends a worker's command through `gitoodo desktop` (turn and
    /// person check) and fails closed without it; a person's own command runs the program.
    #[cfg(unix)]
    #[test]
    fn the_desktop_launcher_sends_workers_through_gitoodo() {
        use std::os::unix::fs::PermissionsExt as _;
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = |path: &Path, text: &str| {
            std::fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let native = home.path().join("native");
        script(&native, "echo native \"$@\"");
        let launcher = bin.join("agent-desktop");
        script(&launcher, "");
        std::fs::write(&launcher, desktop_launcher_text(&native)).unwrap();
        let run = |issue: Option<&str>| {
            let mut command = std::process::Command::new(&launcher);
            command
                .args(["click", "@e1"])
                .env("HOME", home.path())
                .env("PATH", "/usr/bin:/bin")
                .env_remove("GITOODO_WORK")
                .env_remove("GITOODO_ISSUE");
            if let Some(issue) = issue {
                command.env("GITOODO_ISSUE", issue);
            }
            let out = command.output().unwrap();
            (
                out.status.code(),
                String::from_utf8_lossy(&out.stdout).trim().to_owned(),
            )
        };
        assert_eq!(run(None), (Some(0), "native click @e1".to_owned()));
        assert_eq!(run(Some("a/o/r#1")).0, Some(126), "no gitoodo: refused");
        script(&bin.join("gitoodo"), "echo gitoodo \"$@\"");
        assert_eq!(
            run(Some("a/o/r#1")),
            (Some(0), "gitoodo desktop click @e1".to_owned())
        );
    }

    #[test]
    fn destination_check_accepts_mac_windows_and_linux() {
        for system in [
            "Linux x86_64",
            "Windows x86_64",
            "Windows aarch64",
            "Darwin arm64",
        ] {
            assert!(validate_destination(system, &[Agent::Claude, Agent::Codex]).is_ok());
        }
        for system in ["FreeBSD amd64", "Linux riscv64", "unknown"] {
            assert!(validate_destination(system, &[Agent::Codex]).is_err());
            assert!(validate_destination(system, &[]).is_ok());
        }
    }

    #[test]
    fn reply_reports_the_stage_without_secrets() {
        let stopped = Err(StageError {
            stage: "runtime",
            error: fail("Runtime checksum mismatch"),
        });
        let line = reply_line(&stopped);
        let error = parse_reply(line.as_bytes(), Some(1)).unwrap_err();
        assert!(error.message.contains("\"runtime\""));
        assert!(error.message.contains("Runtime checksum mismatch"));
        let mut report = Report::default();
        report.add("codex", Outcome::NeedsLogin, None);
        report.add("claude", Outcome::Kept, None);
        let line = reply_line(&Ok(report.clone()));
        // Noise before the reply (a login banner) does not hide it.
        let parsed = parse_reply(format!("Welcome\n{line}\n").as_bytes(), Some(0)).unwrap();
        assert_eq!(parsed, report);
        assert!(!parsed.complete());
        assert_eq!(parsed.summary(), "Codex: sign in once on that computer");
        assert!(
            parse_reply(b"", Some(127))
                .unwrap_err()
                .message
                .contains("not installed")
        );
    }

    #[test]
    fn only_npm_error_codes_leave_the_worker() {
        let stderr =
            b"npm error code ENOTFOUND\nnpm error request to https://user:secret@registry failed";
        assert_eq!(npm_reason(stderr).as_deref(), Some("ENOTFOUND"));
        assert_eq!(npm_reason(b"npm error code secret value with spaces"), None);
        assert_eq!(npm_reason(b"plain failure"), None);
    }

    #[test]
    fn own_skill_versions_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let files = vec![(
            "SKILL.md".to_owned(),
            b"---\nname: x\n---\n".to_vec(),
            false,
        )];
        assert_eq!(place_skill(dir.path(), "x", &files), Outcome::Ready);
        assert_eq!(place_skill(dir.path(), "x", &files), Outcome::Ready);
        std::fs::create_dir_all(dir.path().join("mine")).unwrap();
        std::fs::write(dir.path().join("mine/SKILL.md"), "own").unwrap();
        assert_eq!(place_skill(dir.path(), "mine", &files), Outcome::Kept);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("mine/SKILL.md")).unwrap(),
            "own"
        );
    }

    #[test]
    fn launcher_retry_preserves_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("codex");
        std::fs::write(&target, b"original").unwrap();
        let managed = format!("{MANAGED_HEADER}exit 0\n");
        install_launcher(dir.path(), &target, managed.as_bytes()).unwrap();
        install_launcher(dir.path(), &target, managed.as_bytes()).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("codex.before-gitoodo")).unwrap(),
            b"original"
        );
        assert_eq!(std::fs::read(&target).unwrap(), managed.as_bytes());
    }

    #[test]
    fn changed_launcher_does_not_overwrite_existing_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("codex");
        std::fs::write(&target, b"new local launcher").unwrap();
        std::fs::write(dir.path().join("codex.before-gitoodo"), b"original").unwrap();
        assert!(install_launcher(dir.path(), &target, MANAGED_HEADER.as_bytes()).is_err());
        assert_eq!(std::fs::read(target).unwrap(), b"new local launcher");
    }

    #[test]
    fn fresh_launcher_retry_does_not_create_a_false_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("codex");
        let managed = format!("{MANAGED_HEADER}exit 0\n");
        install_launcher(dir.path(), &target, managed.as_bytes()).unwrap();
        install_launcher(dir.path(), &target, managed.as_bytes()).unwrap();
        assert!(!dir.path().join("codex.before-gitoodo").exists());
    }

    #[test]
    fn an_api_key_or_unreadable_file_is_no_subscription() {
        assert!(!has_login(Agent::Codex, r#"{"OPENAI_API_KEY":"secret"}"#));
        assert!(!has_login(Agent::Claude, "secret-value"));
        assert!(has_login(
            Agent::Codex,
            r#"{"tokens":{"access_token":"a"}}"#
        ));
        assert!(has_login(
            Agent::Claude,
            r#"{"claudeAiOauth":{"accessToken":"a"}}"#
        ));
        assert!(!has_login(
            Agent::Gemini,
            r#"{"token":{"accessToken":"a"}}"#
        ));
    }

    #[test]
    fn only_desktop_only_setup_can_omit_the_worker_skill() {
        let skill = |name: &str| Skill {
            name: name.into(),
            files: Vec::new(),
        };
        assert!(valid_skills(&[], &[], true));
        assert!(!valid_skills(&[], &[], false));
        assert!(!valid_skills(&[Agent::Codex], &[], true));
        assert!(valid_skills(
            &[Agent::Codex],
            &[skill("gitoodo-questions")],
            true
        ));
        assert!(!valid_skills(&[], &[skill("other")], true));
    }

    /// #1259: the setup carries no sign-in, so no refresh token reaches a second machine.
    #[test]
    fn the_setup_carries_no_sign_in() {
        let prepared = prepare(&[Agent::Claude, Agent::Codex], Vec::new()).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&prepared.0).unwrap();
        assert_eq!(value["logins"], serde_json::json!([]));
    }
}
