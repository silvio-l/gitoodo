//! Remote machines (#429): the guided assistant behind "Add remote machine". It drives the
//! system `ssh`, `ssh-keyscan` and `ssh-keygen` (no SSH library, so the user's agent, config and
//! known hosts keep working) and never puts a password on a command line, in a file or in a
//! message: the password path hands `ssh` an askpass helper that reads it from the system
//! keychain under a non-secret account name.
//!
//! Flow: [`scan`] the host key → the user confirms the fingerprint ([`KnownState::Unknown`]) or is
//! stopped ([`KnownState::Changed`]) → [`trust`] writes it to `known_hosts` → sign-in with a key or
//! a password, by default [`install_key`] turns the password into a key login → [`check`] detects
//! the remote shell (POSIX `sh`, PowerShell or `cmd`, #958) and reports OS, cores, git and every
//! supported coding agent with its login (#957).
//!
//! Slots for later steps (not implemented here): network discovery (#440) fills the machine step
//! with found hosts before [`scan`]; the Gitoodo version check and install (#441) runs after
//! [`check`] and reuses the same [`Target`] and [`SignIn`].

use std::path::{Path, PathBuf};
use std::process::Stdio;

use base64::Engine as _;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt as _;
use tokio::process::Command;

/// Environment variable naming the keychain account the askpass helper reads. Not a secret.
pub const ASKPASS_ACCOUNT_ENV: &str = "GITOODO_ASKPASS_ACCOUNT";

/// Keychain account for a password the user chose to keep for machine `name`.
#[must_use]
pub fn password_account(name: &str) -> String {
    format!("remote-password:{name}")
}

/// Keychain account for a password used once to install a key; deleted right after.
#[must_use]
pub fn transient_password_account(name: &str) -> String {
    format!("remote-password-once:{name}")
}

/// The external programs; `GITOODO_SSH`, `GITOODO_SSH_KEYSCAN` and `GITOODO_SSH_KEYGEN` override
/// them (tests point them at fakes).
#[derive(Debug, Clone)]
pub struct RemoteTools {
    pub ssh: String,
    pub keyscan: String,
    pub keygen: String,
}

impl RemoteTools {
    #[must_use]
    pub fn from_env() -> Self {
        let pick = |var: &str, default: &str| std::env::var(var).unwrap_or_else(|_| default.into());
        Self {
            ssh: pick("GITOODO_SSH", "ssh"),
            keyscan: pick("GITOODO_SSH_KEYSCAN", "ssh-keyscan"),
            keygen: pick("GITOODO_SSH_KEYGEN", "ssh-keygen"),
        }
    }
}

/// Why a step failed; the wire name is the `reason` the UI maps to an explanation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteErrorKind {
    InvalidTarget,
    ToolMissing,
    Unreachable,
    HostKeyChanged,
    HostKeyUnconfirmed,
    AuthFailed,
    KeySetupFailed,
    /// The connection and sign-in worked, but the command failed on the machine (#958): never
    /// worded as "unreachable".
    CommandFailed,
}

impl RemoteErrorKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidTarget => "invalid_target",
            Self::ToolMissing => "tool_missing",
            Self::Unreachable => "unreachable",
            Self::HostKeyChanged => "host_key_changed",
            Self::HostKeyUnconfirmed => "host_key_unconfirmed",
            Self::AuthFailed => "auth_failed",
            Self::KeySetupFailed => "key_setup_failed",
            Self::CommandFailed => "command_failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteError {
    pub kind: RemoteErrorKind,
    pub message: String,
}

impl RemoteError {
    fn new(kind: RemoteErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// The machine as entered by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// The `Host` alias of the user's ssh config this target goes through, if any: `host` is
    /// then the alias, and `ssh` applies the whole block (`IdentityFile`, `IdentitiesOnly`,
    /// `ProxyJump`, `HostKeyAlias`, …) instead of Gitoodo bypassing it with the bare address.
    pub alias: Option<ConfigAlias>,
}

/// A concrete `Host` alias of the user's ssh config, with what it resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigAlias {
    pub alias: String,
    pub host_name: String,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub host_key_alias: Option<String>,
}

impl ConfigAlias {
    #[must_use]
    pub fn of(host: &crate::discovery::ssh_files::ConfigHost) -> Self {
        Self {
            alias: host.alias.clone(),
            host_name: host.host_name.clone(),
            port: host.port,
            user: host.user.clone(),
            host_key_alias: host.host_key_alias.clone(),
        }
    }
}

/// The ssh config alias a typed machine means: the alias itself (any case), or an alias whose
/// `HostName`, port and `User` (if set) are what was typed. The first one in file order wins.
#[must_use]
pub fn find_alias(
    hosts: &[crate::discovery::ssh_files::ConfigHost],
    host: &str,
    port: u16,
    user: &str,
) -> Option<ConfigAlias> {
    let host = host.trim();
    let usable = |h: &&crate::discovery::ssh_files::ConfigHost| safe_word(&h.alias, b"");
    hosts
        .iter()
        .filter(usable)
        .find(|h| h.alias.eq_ignore_ascii_case(host))
        .or_else(|| {
            hosts.iter().filter(usable).find(|h| {
                !h.alias.eq_ignore_ascii_case(&h.host_name)
                    && h.host_name.eq_ignore_ascii_case(host)
                    && h.port.unwrap_or(22) == port
                    && h.user.as_deref().is_none_or(|u| u == user.trim())
            })
        })
        .map(ConfigAlias::of)
}

fn safe_word(value: &str, extra: &[u8]) -> bool {
    !value.is_empty()
        && value.len() <= 253
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c) || extra.contains(&c))
}

impl Target {
    /// # Errors
    /// Host, user or port cannot be passed to `ssh` safely.
    pub fn new(host: &str, port: u16, user: &str) -> Result<Self, RemoteError> {
        let host = host.trim();
        let user = user.trim();
        if !safe_word(host, b":") {
            return Err(RemoteError::new(
                RemoteErrorKind::InvalidTarget,
                "host must be a name or address without spaces or a leading dash",
            ));
        }
        if !safe_word(user, b"") {
            return Err(RemoteError::new(
                RemoteErrorKind::InvalidTarget,
                "user must be letters, digits, dots, dashes or underscores",
            ));
        }
        if port == 0 {
            return Err(RemoteError::new(
                RemoteErrorKind::InvalidTarget,
                "port must be 1-65535",
            ));
        }
        Ok(Self {
            host: host.to_owned(),
            port,
            user: user.to_owned(),
            alias: None,
        })
    }

    /// Goes through `alias` (when given): the target becomes the alias name.
    #[must_use]
    pub fn via(mut self, alias: Option<ConfigAlias>) -> Self {
        if let Some(a) = &alias {
            a.alias.clone_into(&mut self.host);
        }
        self.alias = alias;
        self
    }

    /// The port `ssh` will use: the alias's `Port` wins over the typed one.
    #[must_use]
    pub fn effective_port(&self) -> u16 {
        self.alias
            .as_ref()
            .and_then(|a| a.port)
            .unwrap_or(self.port)
    }

    /// The user `ssh` will use: the alias's `User` wins over the typed one.
    #[must_use]
    pub fn effective_user(&self) -> &str {
        self.alias
            .as_ref()
            .and_then(|a| a.user.as_deref())
            .unwrap_or(&self.user)
    }

    /// The address the host key is fetched from (the alias's `HostName`).
    #[must_use]
    pub fn scan_host(&self) -> &str {
        self.alias.as_ref().map_or(&self.host, |a| &a.host_name)
    }

    /// The `ssh` target stored in the config: `user@host`, or the alias (with `user@` only when
    /// the alias sets no user); the port is stored next to it ([`Self::stored_port`]).
    #[must_use]
    pub fn ssh_target(&self) -> String {
        match &self.alias {
            Some(a) if a.user.is_some() => self.host.clone(),
            _ => format!("{}@{}", self.user, self.host),
        }
    }

    /// The port to store: none for 22 or when the alias sets it.
    #[must_use]
    pub fn stored_port(&self) -> Option<u16> {
        if self.alias.as_ref().is_some_and(|a| a.port.is_some()) {
            return None;
        }
        (self.port != 22).then_some(self.port)
    }

    /// The host as `known_hosts` names it, as `ssh` looks it up: the alias's `HostKeyAlias`,
    /// else its `HostName`, else the host; `[name]:port` off port 22.
    #[must_use]
    pub fn known_hosts_name(&self) -> String {
        let name = self.alias.as_ref().map_or(self.host.as_str(), |a| {
            a.host_key_alias.as_deref().unwrap_or(&a.host_name)
        });
        let port = self.effective_port();
        if port == 22 {
            name.to_owned()
        } else {
            format!("[{name}]:{port}")
        }
    }
}

/// A host key as offered by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostKey {
    pub algorithm: String,
    /// Base64 key blob as in `known_hosts`.
    pub key: String,
    /// `SHA256:…` as `ssh` prints it.
    pub fingerprint: String,
}

/// The `SHA256:` fingerprint of a base64 key blob, as `ssh-keygen -l` prints it.
#[must_use]
pub fn fingerprint(key_b64: &str) -> Option<String> {
    let blob = base64::engine::general_purpose::STANDARD
        .decode(key_b64)
        .ok()?;
    let digest = Sha256::digest(&blob);
    Some(format!(
        "SHA256:{}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(digest)
    ))
}

const PREFERRED: [&str; 4] = [
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "rsa-sha2-512",
    "ssh-rsa",
];

/// Picks the strongest key from `ssh-keyscan` output (`host algo key` per line, `#` comments).
#[must_use]
pub fn parse_keyscan(output: &str) -> Option<HostKey> {
    let keys: Vec<(String, String)> = output
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut parts = l.split_whitespace().skip(1);
            Some((parts.next()?.to_owned(), parts.next()?.to_owned()))
        })
        .collect();
    let rank = |a: &str| {
        PREFERRED
            .iter()
            .position(|p| *p == a)
            .unwrap_or(PREFERRED.len())
    };
    let (algorithm, key) = keys.into_iter().min_by_key(|(a, _)| rank(a))?;
    let fingerprint = fingerprint(&key)?;
    Some(HostKey {
        algorithm,
        key,
        fingerprint,
    })
}

/// What `known_hosts` says about a scanned key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KnownState {
    /// Same key already trusted.
    Known,
    /// First contact: the user must confirm the fingerprint.
    Unknown,
    /// A different key of the same type is trusted: possible attack, the flow stops.
    Changed,
}

/// Compares `key` with the plain entries for `name` in a `known_hosts` text. Hashed entries
/// (`|1|…`) are matched by [`scan`] through `ssh-keygen -F` ([`keygen_found_state`]).
#[must_use]
pub fn known_state(known_hosts: &str, name: &str, key: &HostKey) -> KnownState {
    let mut state = KnownState::Unknown;
    for line in known_hosts.lines() {
        let mut parts = line.split_whitespace();
        let (Some(names), Some(algorithm), Some(blob)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if names.starts_with('@') || !names.split(',').any(|n| n == name) {
            continue;
        }
        if algorithm == key.algorithm {
            if blob == key.key {
                return KnownState::Known;
            }
            state = KnownState::Changed;
        }
    }
    state
}

/// The `known_hosts` line that trusts `key` for `target`.
#[must_use]
pub fn known_hosts_line(target: &Target, key: &HostKey) -> String {
    format!(
        "{} {} {}\n",
        target.known_hosts_name(),
        key.algorithm,
        key.key
    )
}

/// Default `known_hosts` of the user.
#[must_use]
pub fn default_known_hosts() -> Option<PathBuf> {
    crate::agent::detect::home_dir().map(|h| h.join(".ssh").join("known_hosts"))
}

/// Asks the server for its host key (no sign-in) and compares it with `known_hosts`.
///
/// # Errors
/// `ssh-keyscan` is missing or the host answered with no usable key.
pub async fn scan(
    tools: &RemoteTools,
    target: &Target,
    known_hosts: &Path,
) -> Result<(HostKey, KnownState), RemoteError> {
    let port = target.effective_port().to_string();
    let args = ["-T", "10", "-p", port.as_str(), "--", target.scan_host()];
    let out = run(&tools.keyscan, &args, &[], None).await?;
    let key = parse_keyscan(&out.stdout).ok_or_else(|| {
        RemoteError::new(
            RemoteErrorKind::Unreachable,
            format!(
                "no host key from {}: {}",
                target.scan_host(),
                out.stderr.trim()
            ),
        )
    })?;
    let text = std::fs::read_to_string(known_hosts).unwrap_or_default();
    let name = target.known_hosts_name();
    let mut state = known_state(&text, &name, &key);
    if state == KnownState::Unknown && text.lines().any(|l| l.starts_with("|1|")) {
        // Hashed entries cannot be matched by name; `ssh-keygen -F` does the hashing.
        state = hashed_state(tools, &name, known_hosts, &key).await;
    }
    Ok((key, state))
}

/// Asks `ssh-keygen -F` for the entries (plain or hashed) of `name` and compares their keys.
/// Any failure of the tool means "nothing found".
async fn hashed_state(
    tools: &RemoteTools,
    name: &str,
    known_hosts: &Path,
    key: &HostKey,
) -> KnownState {
    let file = known_hosts.display().to_string();
    let args = ["-F", name, "-f", file.as_str()];
    match run(&tools.keygen, &args, &[], None).await {
        Ok(out) => keygen_found_state(&out.stdout, key),
        Err(_) => KnownState::Unknown,
    }
}

/// Compares `key` with the entries `ssh-keygen -F` printed for the host (`# Host … found` comments
/// and the key lines whose first field is the possibly hashed host).
#[must_use]
pub fn keygen_found_state(output: &str, key: &HostKey) -> KnownState {
    let mut state = KnownState::Unknown;
    for line in output.lines().filter(|l| !l.starts_with('#')) {
        let mut parts = line.split_whitespace();
        let (Some(names), Some(algorithm), Some(blob)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if names.starts_with('@') || algorithm != key.algorithm {
            continue;
        }
        if blob == key.key {
            return KnownState::Known;
        }
        state = KnownState::Changed;
    }
    state
}

/// Trusts `key` after the user confirmed `confirmed` (the fingerprint shown to them). Refuses a
/// changed key and a fingerprint that is not the scanned one.
///
/// # Errors
/// The key changed, the confirmation does not match or `known_hosts` cannot be written.
pub fn trust(
    target: &Target,
    key: &HostKey,
    confirmed: &str,
    known_hosts: &Path,
) -> Result<(), RemoteError> {
    if confirmed != key.fingerprint {
        return Err(RemoteError::new(
            RemoteErrorKind::HostKeyUnconfirmed,
            "the confirmed fingerprint is not the one the host offers now",
        ));
    }
    let text = std::fs::read_to_string(known_hosts).unwrap_or_default();
    match known_state(&text, &target.known_hosts_name(), key) {
        KnownState::Known => Ok(()),
        KnownState::Changed => Err(changed()),
        KnownState::Unknown => append_known(known_hosts, &known_hosts_line(target, key)),
    }
}

fn changed() -> RemoteError {
    RemoteError::new(
        RemoteErrorKind::HostKeyChanged,
        "the host key differs from the trusted one",
    )
}

fn append_known(path: &Path, line: &str) -> Result<(), RemoteError> {
    use std::io::Write as _;
    let io = |e: std::io::Error| {
        RemoteError::new(RemoteErrorKind::KeySetupFailed, format!("known_hosts: {e}"))
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(io)?;
    file.write_all(line.as_bytes()).map_err(io)
}

/// How `ssh` signs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignIn {
    /// The user's keys and agent; never prompts.
    Key,
    /// Password from the keychain via `helper` (an askpass program) under `account`.
    Password { helper: PathBuf, account: String },
}

impl SignIn {
    /// The `-o` options of this sign-in (shared by the assistant and every later connection).
    #[must_use]
    pub fn options(&self) -> Vec<&'static str> {
        match self {
            Self::Key => vec!["-o", "BatchMode=yes"],
            Self::Password { .. } => vec![
                "-o",
                "BatchMode=no",
                "-o",
                "PubkeyAuthentication=no",
                "-o",
                "PreferredAuthentications=password,keyboard-interactive",
                "-o",
                "NumberOfPasswordPrompts=1",
            ],
        }
    }

    /// Environment for `ssh`: the helper and the account name, never the password itself.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        match self {
            Self::Key => Vec::new(),
            Self::Password { helper, account } => vec![
                ("SSH_ASKPASS".into(), helper.display().to_string()),
                ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
                ("DISPLAY".into(), ":0".into()),
                (ASKPASS_ACCOUNT_ENV.into(), account.clone()),
            ],
        }
    }
}

/// Arguments for running `command` on `target`: strict host key checking against `known_hosts`
/// and `--` before the host so nothing user-entered is read as an option.
#[must_use]
pub fn ssh_args(
    target: &Target,
    sign_in: &SignIn,
    known_hosts: &Path,
    command: &str,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-o".into(),
        "StrictHostKeyChecking=yes".into(),
        "-o".into(),
        format!("UserKnownHostsFile={}", known_hosts.display()),
        "-o".into(),
        "ConnectTimeout=10".into(),
    ];
    // Through an alias, its own Port and User apply; only what it leaves open is passed.
    let alias = target.alias.as_ref();
    if alias.is_none_or(|a| a.port.is_none()) {
        args.extend(["-p".into(), target.port.to_string()]);
    }
    if alias.is_none_or(|a| a.user.is_none()) {
        args.extend(["-l".into(), target.user.clone()]);
    }
    args.extend(sign_in.options().into_iter().map(str::to_owned));
    args.extend(["--".into(), target.host.clone(), command.into()]);
    args
}

struct Output {
    stdout: String,
    stderr: String,
}

async fn run(
    program: &str,
    args: &[&str],
    env: &[(String, String)],
    stdin: Option<&[u8]>,
) -> Result<Output, RemoteError> {
    let (out, code) = run_status(program, args, env, stdin).await?;
    if code == Some(0) {
        Ok(out)
    } else {
        Err(classify(&out.stderr))
    }
}

/// Exit status `ssh` uses for its own failures (connection, host key, sign-in); any other status
/// is the remote command's.
pub const SSH_FAILED: i32 = 255;

/// Names a failed `ssh` run from its exit status: `ssh`'s own failure ([`SSH_FAILED`] or a
/// signal) is classified from stderr, any other status means the connection worked and the
/// command failed there.
#[must_use]
pub fn classify_exit(code: Option<i32>, stderr: &str) -> RemoteError {
    if code.is_none_or(|c| c == SSH_FAILED) {
        return classify(stderr);
    }
    let text = stderr.trim();
    // PowerShell names the error in its last lines (`FullyQualifiedErrorId : …`); keep a few.
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(6)..].join("\n");
    RemoteError::new(
        RemoteErrorKind::CommandFailed,
        if tail.is_empty() {
            format!(
                "the command failed on the machine (exit status {})",
                code.unwrap_or(-1)
            )
        } else {
            tail
        },
    )
}

async fn run_status(
    program: &str,
    args: &[&str],
    env: &[(String, String)],
    stdin: Option<&[u8]>,
) -> Result<(Output, Option<i32>), RemoteError> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| RemoteError::new(RemoteErrorKind::ToolMissing, format!("{program}: {e}")))?;
    if let (Some(data), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let _ = pipe.write_all(data).await;
        drop(pipe);
    }
    let out = child
        .wait_with_output()
        .await
        .map_err(|e| RemoteError::new(RemoteErrorKind::Unreachable, format!("{program}: {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    Ok((Output { stdout, stderr }, out.status.code()))
}

/// Names an `ssh` failure from its stderr.
#[must_use]
pub fn classify(stderr: &str) -> RemoteError {
    let text = stderr.trim();
    let kind = if text.contains("REMOTE HOST IDENTIFICATION HAS CHANGED")
        || text.contains("Host key verification failed")
    {
        RemoteErrorKind::HostKeyChanged
    } else if text.contains("Permission denied") || text.contains("Too many authentication") {
        RemoteErrorKind::AuthFailed
    } else {
        RemoteErrorKind::Unreachable
    };
    RemoteError::new(kind, text.lines().last().unwrap_or("connection failed"))
}

/// What a sign-in with the user's keys alone said, before the user picks a method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyTest {
    /// The keys (or agent, or the config's `IdentityFile`) sign in.
    Works,
    /// The machine refuses the keys: a password sign-in sets one up.
    Denied,
    Unreachable,
    Timeout,
    /// The host key is not the confirmed one.
    HostKeyChanged,
}

/// Names a failed key test from the stderr of `ssh`.
#[must_use]
pub fn key_test_result(stderr: &str) -> KeyTest {
    match classify(stderr).kind {
        RemoteErrorKind::HostKeyChanged => KeyTest::HostKeyChanged,
        RemoteErrorKind::AuthFailed => KeyTest::Denied,
        _ if stderr.to_ascii_lowercase().contains("timed out") => KeyTest::Timeout,
        _ => KeyTest::Unreachable,
    }
}

/// How long the key test waits for the machine.
pub const KEY_TEST_TIMEOUT_SECONDS: u32 = 5;

/// Signs in once with the user's keys only (`BatchMode`: never a prompt) and runs `exit`.
/// Nothing is saved: the scanned `key` (already confirmed by the user) is trusted in a temporary
/// copy of `known_hosts`, so `StrictHostKeyChecking=yes` holds and no key is added to the user's
/// file. Returns the result and `ssh`'s last line for the technical details.
pub async fn key_test(
    tools: &RemoteTools,
    target: &Target,
    key: &HostKey,
    known_hosts: &Path,
) -> (KeyTest, String) {
    let mut text = std::fs::read_to_string(known_hosts).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&known_hosts_line(target, key));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let copy =
        std::env::temp_dir().join(format!("gitoodo-key-test-{}-{nanos}", std::process::id()));
    if let Err(e) = std::fs::write(&copy, text) {
        return (KeyTest::Unreachable, format!("known_hosts copy: {e}"));
    }
    let timeout = format!("ConnectTimeout={KEY_TEST_TIMEOUT_SECONDS}");
    let args: Vec<String> = ssh_args(target, &SignIn::Key, &copy, "exit")
        .into_iter()
        .map(|a| {
            if a == "ConnectTimeout=10" {
                timeout.clone()
            } else {
                a
            }
        })
        .collect();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = run(&tools.ssh, &refs, &[], None).await;
    let _ = std::fs::remove_file(&copy);
    match result {
        Ok(_) => (KeyTest::Works, String::new()),
        Err(e) => (key_test_result(&e.message), e.message),
    }
}

async fn remote(
    tools: &RemoteTools,
    target: &Target,
    sign_in: &SignIn,
    known_hosts: &Path,
    command: &str,
    stdin: Option<&[u8]>,
) -> Result<String, RemoteError> {
    let args = ssh_args(target, sign_in, known_hosts, command);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let (out, code) = run_status(&tools.ssh, &refs, &sign_in.env(), stdin).await?;
    if code == Some(0) {
        Ok(out.stdout)
    } else {
        Err(classify_exit(code, &out.stderr))
    }
}

/// Keychain accounts the askpass helper may read; never forge tokens.
#[must_use]
pub fn askpass_allowed(account: &str) -> bool {
    account.starts_with("remote-password:") || account.starts_with("remote-password-once:")
}

/// When this process runs as `SSH_ASKPASS` (the environment names a keychain account), prints
/// that password on stdout for `ssh` and returns whether that worked; `None` otherwise. Shared by
/// the app and the CLI, so the dispatcher can use stored passwords too. The password goes only
/// to stdout, never to a log or error text.
#[must_use]
pub fn askpass_serve() -> Option<bool> {
    askpass_serve_from(&crate::secrets::KeyringStore::new())
}

/// [`askpass_serve`] reading from `store`, for a build that keeps its passwords under its own
/// keychain service (the test access build of the app).
#[must_use]
pub fn askpass_serve_from(store: &dyn crate::secrets::SecretStore) -> Option<bool> {
    use std::io::Write as _;
    let account = std::env::var(ASKPASS_ACCOUNT_ENV).ok()?;
    Some(
        askpass_allowed(&account)
            && matches!(store.get(&account), Ok(Some(password))
                if writeln!(std::io::stdout(), "{}", password.expose()).is_ok()),
    )
}

/// Appends the public key from stdin to `authorized_keys` once.
pub const INSTALL_KEY_SCRIPT: &str = "umask 077; mkdir -p ~/.ssh && touch ~/.ssh/authorized_keys \
&& k=$(cat) && (grep -qxF \"$k\" ~/.ssh/authorized_keys || printf '%s\\n' \"$k\" >> ~/.ssh/authorized_keys)";

/// The Windows counterpart of [`INSTALL_KEY_SCRIPT`] for `public_key` (a public key, not a
/// secret). Windows OpenSSH reads an administrator's keys from
/// `%ProgramData%\ssh\administrators_authorized_keys` (only Administrators and SYSTEM may have
/// access to it), everyone else's from `~\.ssh\authorized_keys`.
#[must_use]
pub fn install_key_powershell(public_key: &str) -> String {
    format!(
        "$k={key}; \
$admin=([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator); \
if($admin){{$f=Join-Path $env:ProgramData 'ssh\\administrators_authorized_keys'}}else{{$d=Join-Path $HOME '.ssh'; New-Item -ItemType Directory -Force -Path $d | Out-Null; $f=Join-Path $d 'authorized_keys'}}; \
$new=-not (Test-Path -LiteralPath $f); \
if($new -or -not (Get-Content -LiteralPath $f | Where-Object {{ $_.Trim() -eq $k }})){{Add-Content -LiteralPath $f -Value $k -Encoding ascii}}; \
if($new -and $admin){{icacls $f /inheritance:r /grant '*S-1-5-32-544:F' /grant '*S-1-5-18:F' | Out-Null}}",
        key = ps_literal(public_key.trim()),
    )
}

/// The user's public key in `ssh_dir`, created (ed25519, no passphrase) when there is none.
///
/// # Errors
/// No key exists and `ssh-keygen` fails.
pub async fn local_public_key(tools: &RemoteTools, ssh_dir: &Path) -> Result<String, RemoteError> {
    for name in ["id_ed25519.pub", "id_ecdsa.pub", "id_rsa.pub"] {
        if let Ok(key) = std::fs::read_to_string(ssh_dir.join(name)) {
            return Ok(key.trim().to_owned());
        }
    }
    let setup = |e: String| RemoteError::new(RemoteErrorKind::KeySetupFailed, e);
    std::fs::create_dir_all(ssh_dir).map_err(|e| setup(e.to_string()))?;
    let path = ssh_dir.join("id_ed25519");
    let path_str = path.display().to_string();
    let args = [
        "-t",
        "ed25519",
        "-N",
        "",
        "-q",
        "-C",
        "gitoodo",
        "-f",
        path_str.as_str(),
    ];
    run(&tools.keygen, &args, &[], None)
        .await
        .map_err(|e| setup(e.message))?;
    std::fs::read_to_string(ssh_dir.join("id_ed25519.pub"))
        .map(|k| k.trim().to_owned())
        .map_err(|e| setup(e.to_string()))
}

/// Uses the password once to install `public_key`, then proves a key login works.
///
/// # Errors
/// Sign-in with the password fails, the key cannot be added or the key login fails.
pub async fn install_key(
    tools: &RemoteTools,
    target: &Target,
    password: &SignIn,
    known_hosts: &Path,
    public_key: &str,
) -> Result<(), RemoteError> {
    let line = format!("{public_key}\n");
    let shell = detect_shell(tools, target, password, known_hosts).await?;
    if shell.is_windows() {
        let command = powershell_command(&install_key_powershell(public_key));
        remote(tools, target, password, known_hosts, &command, None).await?;
    } else {
        remote(
            tools,
            target,
            password,
            known_hosts,
            INSTALL_KEY_SCRIPT,
            Some(line.as_bytes()),
        )
        .await?;
    }
    remote(tools, target, &SignIn::Key, known_hosts, "exit", None)
        .await
        .map_err(|e| RemoteError::new(RemoteErrorKind::KeySetupFailed, e.message))?;
    Ok(())
}

/// The shell the machine's ssh server runs a command in (#958). A Windows OpenSSH server runs
/// PowerShell or cmd, every other machine a POSIX shell; Gitoodo detects it once with
/// [`SHELL_PROBE`] and keeps it with the machine, so every later command is written for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteShell {
    /// `sh`, `bash`, `zsh`, … (Linux, macOS).
    #[default]
    Posix,
    /// Windows PowerShell or PowerShell 7 (the usual Windows OpenSSH setting).
    #[serde(rename = "powershell")]
    PowerShell,
    /// `cmd.exe` (Windows OpenSSH's default without a `DefaultShell`).
    Cmd,
}

impl RemoteShell {
    #[must_use]
    pub const fn is_windows(self) -> bool {
        matches!(self, Self::PowerShell | Self::Cmd)
    }

    #[must_use]
    pub const fn is_posix(&self) -> bool {
        matches!(self, Self::Posix)
    }

    /// The command line for this shell: `posix` as it is, or the PowerShell `script` wrapped by
    /// [`powershell_command`] (which PowerShell and cmd both start the same way).
    #[must_use]
    pub fn command(self, posix: &str, powershell: &str) -> String {
        if self.is_windows() {
            powershell_command(powershell)
        } else {
            posix.to_owned()
        }
    }
}

/// One command every shell runs without an error, with a different answer each (#958):
/// sh prints `gitoodo-shell %OS%` (no `$PSEdition` variable), PowerShell prints each word on its
/// own line with its edition (`Desktop` or `Core`) and leaves `%OS%` alone, cmd expands `%OS%` to
/// `Windows_NT` and leaves `$PSEdition` alone.
pub const SHELL_PROBE: &str = "echo gitoodo-shell %OS% $PSEdition";

/// The shell behind the output of [`SHELL_PROBE`]; `None` when the marker is missing (the
/// command did not run as expected).
#[must_use]
pub fn parse_shell(output: &str) -> Option<RemoteShell> {
    let words: Vec<&str> = output.split_whitespace().collect();
    if !words.contains(&"gitoodo-shell") {
        return None;
    }
    Some(if words.contains(&"Windows_NT") {
        RemoteShell::Cmd
    } else if words.iter().any(|w| matches!(*w, "Desktop" | "Core")) {
        RemoteShell::PowerShell
    } else {
        RemoteShell::Posix
    })
}

/// Runs a PowerShell `script` from PowerShell or cmd alike: `-EncodedCommand` (UTF-16LE,
/// base64) needs no quoting in either shell. Progress bars are switched off, so nothing but the
/// script's own output comes back, and a stopping error leaves as one plain line with exit
/// status 1 (PowerShell would otherwise write it as XML to a redirected error stream).
#[must_use]
pub fn powershell_command(script: &str) -> String {
    let full = format!(
        "$ProgressPreference='SilentlyContinue'; \
trap {{ [Console]::Error.WriteLine($_.Exception.Message); exit 1 }}; {script}"
    );
    let utf16: Vec<u8> = full.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!(
        "powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {}",
        base64::engine::general_purpose::STANDARD.encode(utf16)
    )
}

/// A PowerShell string literal of `text` (single quotes doubled).
#[must_use]
pub fn ps_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Asks the machine which shell runs its commands.
///
/// # Errors
/// The machine cannot be reached or signed in to, or the probe printed something unexpected.
pub async fn detect_shell(
    tools: &RemoteTools,
    target: &Target,
    sign_in: &SignIn,
    known_hosts: &Path,
) -> Result<RemoteShell, RemoteError> {
    let out = remote(tools, target, sign_in, known_hosts, SHELL_PROBE, None).await?;
    parse_shell(&out).ok_or_else(|| {
        RemoteError::new(
            RemoteErrorKind::CommandFailed,
            format!(
                "the machine's shell did not run a plain echo: {}",
                out.trim().lines().last().unwrap_or("no output")
            ),
        )
    })
}

/// A coding agent whose presence and login the check reports (#957). On the wire it is
/// `claude`, `gemini` or `codex`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Claude,
    Gemini,
    Codex,
    /// Antigravity (`agy`), Google's agent for subscriptions.
    Antigravity,
    /// OpenCode and Pi (#1821).
    #[serde(rename = "opencode")]
    OpenCode,
    Pi,
    /// The ACP agent the user configures (#1821): its command line belongs to this computer, so
    /// no worker machine is checked for it or runs it.
    Acp,
}

impl Agent {
    /// Every agent a worker machine can run, in the order the app lists them.
    pub const ALL: [Self; 6] = [
        Self::Claude,
        Self::Codex,
        Self::Antigravity,
        Self::Gemini,
        Self::OpenCode,
        Self::Pi,
    ];

    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "claude" | "claude_code" => Some(Self::Claude),
            "gemini" => Some(Self::Gemini),
            "antigravity" | "agy" => Some(Self::Antigravity),
            "codex" => Some(Self::Codex),
            "opencode" => Some(Self::OpenCode),
            "pi" => Some(Self::Pi),
            "acp" => Some(Self::Acp),
            _ => None,
        }
    }

    /// The wire name (`claude`, `gemini`, `codex`).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::Acp => "acp",
        }
    }

    /// The agent as the dispatcher names it.
    #[must_use]
    pub const fn kind(self) -> crate::agent::AgentKind {
        match self {
            Self::Claude => crate::agent::AgentKind::ClaudeCode,
            Self::Gemini => crate::agent::AgentKind::Gemini,
            Self::Antigravity => crate::agent::AgentKind::Antigravity,
            Self::Codex => crate::agent::AgentKind::Codex,
            Self::OpenCode => crate::agent::AgentKind::OpenCode,
            Self::Pi => crate::agent::AgentKind::Pi,
            Self::Acp => crate::agent::AgentKind::Acp,
        }
    }

    #[must_use]
    pub const fn of(kind: crate::agent::AgentKind) -> Self {
        match kind {
            crate::agent::AgentKind::ClaudeCode => Self::Claude,
            crate::agent::AgentKind::Gemini => Self::Gemini,
            crate::agent::AgentKind::Antigravity => Self::Antigravity,
            crate::agent::AgentKind::Codex => Self::Codex,
            crate::agent::AgentKind::OpenCode => Self::OpenCode,
            crate::agent::AgentKind::Pi => Self::Pi,
            crate::agent::AgentKind::Acp => Self::Acp,
        }
    }

    const fn program(self) -> &'static str {
        self.kind().program()
    }

    /// File that exists after a login, relative to the home folder (Linux and Windows; macOS
    /// keeps Claude's in the Keychain).
    const fn login_file(self) -> &'static str {
        match self {
            Self::Claude => ".claude/.credentials.json",
            Self::Gemini => ".gemini/oauth_creds.json",
            Self::Codex => ".codex/auth.json",
            // Stored provider logins; local models need none, so a missing file proves nothing.
            Self::OpenCode => ".local/share/opencode/auth.json",
            Self::Pi => ".pi/agent/auth.json",
            // Antigravity's file where it has no keyring (ssh sessions, Windows worker machines,
            // #2251); a login in the keyring leaves no file, so its absence proves nothing.
            Self::Antigravity => ".gemini/antigravity-cli/antigravity-oauth-token",
            Self::Acp => "",
        }
    }

    /// The login state when the login file is missing: Codex may keep its login in the system
    /// keyring or below `CODEX_HOME`, so, as on this computer, its absence proves nothing.
    const fn without_file(self) -> &'static str {
        match self {
            Self::Codex | Self::Antigravity | Self::OpenCode | Self::Pi | Self::Acp => "unknown",
            Self::Claude | Self::Gemini => "no",
        }
    }
}

/// Exit status of `security find-generic-password` for "item not found".
const KEYCHAIN_NOT_FOUND: u8 = 44;

/// Folders a non-interactive ssh session often lacks in its `PATH`, where the agents install
/// (the same places [`crate::agent::detect::common_dirs`] searches on this computer).
const POSIX_EXTRA_PATH: &str = "$HOME/.local/bin:$HOME/.claude/local:$HOME/.npm-global/bin:\
$HOME/.bun/bin:$HOME/.volta/bin:/opt/homebrew/bin:/usr/local/bin";

const POSIX_SYSTEM: &str = crate::satellite_host::remote_system!();

/// The POSIX check: one round trip of `key=value` lines the report is parsed from. Every agent is
/// looked up (`PATH` and the usual install folders), asked for its version and checked for a
/// login.
///
/// Claude Code keeps its login in the macOS login keychain ("Claude Code-credentials"); the
/// script only asks whether that item exists (no `-w`, so the secret is never read or printed).
/// A keychain that cannot be queried over ssh (other exit status) stays `unknown`.
#[must_use]
pub fn check_script_posix() -> String {
    let mut script = format!(
        "PATH=\"{POSIX_EXTRA_PATH}:$PATH\"; {POSIX_SYSTEM}echo \"os=$s\"; \
echo \"cores=$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null)\"; \
echo \"git=$(command -v git)\"; \
g=\"$HOME/.local/bin/gitoodo\"; if [ -x \"$g\" ] && o=$(\"$g\" worker-check 2>/dev/null); then echo \"$o\"; exit 0; fi; "
    );
    for agent in Agent::ALL {
        let id = agent.id();
        let darwin = if agent == Agent::Claude {
            format!(
                "security find-generic-password -s \"Claude Code-credentials\" >/dev/null 2>&1; \
case $? in 0) echo login.{id}=yes;; {KEYCHAIN_NOT_FOUND}) echo login.{id}=no;; *) echo login.{id}=unknown;; esac"
            )
        } else {
            format!("echo login.{id}={}", agent.without_file())
        };
        script.push_str(&format!(
            "p=$(command -v {program}); echo \"agent.{id}=$p\"; \
if [ -n \"$p\" ]; then echo \"version.{id}=$(\"$p\" --version </dev/null 2>/dev/null | head -n 1)\"; fi; \
if [ -f ~/{file} ]; then echo login.{id}=yes; elif [ \"$(uname -s)\" = Darwin ]; then {darwin}; \
else echo login.{id}={missing}; fi; ",
            program = agent.program(),
            file = agent.login_file(),
            missing = agent.without_file(),
        ));
    }
    script
}

/// The Windows check as a PowerShell script, with the same `key=value` lines as
/// [`check_script_posix`]. The system is `Windows <arch>` in the words of `uname -m`.
#[must_use]
pub fn check_script_powershell() -> String {
    let mut script = String::from(
        "$a=$env:PROCESSOR_ARCHITEW6432; if(-not $a){$a=$env:PROCESSOR_ARCHITECTURE}; \
$m=switch($a){'AMD64'{'x86_64'} 'ARM64'{'aarch64'} default{$a}}; \
\"os=Windows $m\"; \"cores=$([Environment]::ProcessorCount)\"; \
$dirs=@(\"$HOME\\.local\\bin\",\"$HOME\\.claude\\local\",\"$env:APPDATA\\npm\",\"$HOME\\.npm-global\",\"$HOME\\.bun\\bin\",\"$HOME\\.volta\\bin\"); \
function Find-Tool($n){$c=Get-Command $n -CommandType Application,ExternalScript -ErrorAction SilentlyContinue | Select-Object -First 1; \
if($c){return $c.Source}; foreach($d in $dirs){foreach($e in '.exe','.cmd','.ps1'){$p=Join-Path $d ($n+$e); \
if(Test-Path -LiteralPath $p){return $p}}}; return ''}; \
\"git=$(Find-Tool git)\"; \
$g=Join-Path $HOME '.local\\bin\\gitoodo.exe'; if(Test-Path -LiteralPath $g){$o=& $g worker-check 2>$null; \
if($LASTEXITCODE -eq 0 -and $o){$o; exit 0}}; ",
    );
    for agent in Agent::ALL {
        let id = agent.id();
        let missing = agent.without_file();
        // Without a login file `Test-Path "$HOME\"` would find the home folder: a yes for a
        // machine nobody signed in on (hpbox, #2251).
        let login = match agent.login_file() {
            "" => format!("'login.{id}={missing}'"),
            file => format!(
                "if(Test-Path -LiteralPath \"$HOME\\{file}\" -PathType Leaf){{'login.{id}=yes'}}else{{'login.{id}={missing}'}}",
                file = file.replace('/', "\\"),
            ),
        };
        script.push_str(&format!(
            "$p=Find-Tool {program}; \"agent.{id}=$p\"; \
if($p){{$v=& $p --version 2>$null | Select-Object -First 1; \"version.{id}=$v\"}}; \
{login}; ",
            program = agent.program(),
        ));
    }
    script
}

/// The check command for `shell`.
#[must_use]
pub fn check_command(shell: RemoteShell) -> String {
    shell.command(&check_script_posix(), &check_script_powershell())
}

/// Login state of a coding agent on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Login {
    Yes,
    No,
    /// Cannot be seen from outside (e.g. the macOS keychain cannot be queried over ssh).
    Unknown,
    /// Its status reads signed in, but the agent says the login no longer works (#994), e.g. a
    /// revoked refresh token: sign in again there. Only `gitoodo worker-check` finds this.
    Expired,
}

/// A piece the machine lacks; the UI explains each with its next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    UnsupportedOs,
    Git,
    /// Not one coding agent is installed and signed in there.
    NoAgent,
}

/// One coding agent on the machine (#957).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct AgentReport {
    pub agent: Agent,
    pub installed: bool,
    pub login: Login,
    /// First line of `<agent> --version`, when installed and it answered.
    pub version: Option<String>,
    /// Installed and not known to be signed out or expired: workers may run with it there.
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// `uname -sm`, e.g. `Linux x86_64`; `Windows x86_64` on Windows.
    pub os: String,
    pub shell: RemoteShell,
    /// Processor cores, when the machine told them (the automatic worker count follows them).
    pub cores: Option<u32>,
    pub git: bool,
    /// Every supported agent, ready or not.
    pub agents: Vec<AgentReport>,
    pub missing: Vec<Missing>,
}

impl Report {
    /// The agents workers can run with there.
    #[must_use]
    pub fn ready_agents(&self) -> Vec<Agent> {
        self.agents
            .iter()
            .filter(|a| a.ready)
            .map(|a| a.agent)
            .collect()
    }
}

/// Whether workers can run on a machine with this system (`uname -sm` or `Windows <arch>`).
#[must_use]
pub fn supported_os(os: &str) -> bool {
    ["Linux", "Darwin", "Windows"]
        .iter()
        .any(|p| os.split_whitespace().next() == Some(*p))
}

/// Parses the output of the check of `shell` ([`check_command`]).
#[must_use]
pub fn parse_report(output: &str, shell: RemoteShell) -> Report {
    let value = |key: &str| {
        output
            .lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let os = value("os");
    let git = !value("git").is_empty();
    let cores = value("cores").parse().ok().filter(|n| *n > 0);
    let agents: Vec<AgentReport> = Agent::ALL
        .iter()
        .map(|&agent| {
            let id = agent.id();
            let installed = !value(&format!("agent.{id}")).is_empty();
            let login = match value(&format!("login.{id}")).as_str() {
                "yes" => Login::Yes,
                "unknown" => Login::Unknown,
                "expired" => Login::Expired,
                _ => Login::No,
            };
            let version = Some(value(&format!("version.{id}")))
                .filter(|v| installed && !v.is_empty())
                .map(|v| v.chars().take(80).collect());
            AgentReport {
                agent,
                installed,
                login,
                version,
                ready: installed && !matches!(login, Login::No | Login::Expired),
            }
        })
        .collect();
    let mut missing = Vec::new();
    if !supported_os(&os) {
        missing.push(Missing::UnsupportedOs);
    }
    if !git {
        missing.push(Missing::Git);
    }
    if !agents.iter().any(|a| a.ready) {
        missing.push(Missing::NoAgent);
    }
    Report {
        os,
        shell,
        cores,
        git,
        agents,
        missing,
    }
}

/// Signs in, detects the shell and checks OS, git and every coding agent with its login.
///
/// # Errors
/// The machine cannot be reached, the host key changed, sign-in fails, or the check itself
/// failed there ([`RemoteErrorKind::CommandFailed`], never "unreachable").
pub async fn check(
    tools: &RemoteTools,
    target: &Target,
    sign_in: &SignIn,
    known_hosts: &Path,
) -> Result<Report, RemoteError> {
    let shell = detect_shell(tools, target, sign_in, known_hosts).await?;
    let out = remote(
        tools,
        target,
        sign_in,
        known_hosts,
        &check_command(shell),
        None,
    )
    .await?;
    Ok(parse_report(&out, shell))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

    fn host_key(key: &str) -> HostKey {
        HostKey {
            algorithm: "ssh-ed25519".into(),
            key: key.into(),
            fingerprint: fingerprint(key).unwrap(),
        }
    }

    /// `Host pc840` of the reported case: own key, `HostKeyAlias`, user set.
    fn pc840() -> crate::discovery::ssh_files::ConfigHost {
        crate::discovery::ssh_files::ConfigHost {
            alias: "pc840".into(),
            host_name: "pc-840g8.local".into(),
            port: None,
            user: Some("alex".into()),
            identity_file: Some("~/.ssh/id_ed25519_pc840".into()),
            host_key_alias: Some("pc840".into()),
        }
    }

    #[test]
    fn a_typed_machine_prefers_its_ssh_config_alias() {
        let hosts = [pc840()];
        // The alias itself, in any case.
        assert_eq!(find_alias(&hosts, "PC840", 22, "x").unwrap().alias, "pc840");
        // Its HostName with the same user and port.
        assert_eq!(
            find_alias(&hosts, "pc-840g8.local", 22, "alex")
                .unwrap()
                .alias,
            "pc840"
        );
        // Another user or port is another way in: no alias.
        assert_eq!(find_alias(&hosts, "pc-840g8.local", 22, "root"), None);
        assert_eq!(find_alias(&hosts, "pc-840g8.local", 2222, "alex"), None);
        assert_eq!(find_alias(&hosts, "other", 22, "alex"), None);
    }

    #[test]
    fn an_alias_target_lets_ssh_apply_the_whole_host_block() {
        let alias = find_alias(&[pc840()], "pc-840g8.local", 22, "alex");
        let t = Target::new("pc-840g8.local", 22, "alex")
            .unwrap()
            .via(alias);
        assert_eq!(t.host, "pc840");
        assert_eq!(t.scan_host(), "pc-840g8.local");
        // ssh looks the key up under HostKeyAlias.
        assert_eq!(t.known_hosts_name(), "pc840");
        assert_eq!(t.ssh_target(), "pc840");
        assert_eq!(t.stored_port(), None);
        let args = ssh_args(&t, &SignIn::Key, Path::new("/kh"), "true");
        // The alias sets the user; the port it leaves open is the typed one.
        assert!(!args.iter().any(|a| a == "-l"), "{args:?}");
        assert!(args.windows(2).any(|w| w[0] == "-p" && w[1] == "22"));
        assert_eq!(args[args.len() - 2], "pc840");
        // Without HostKeyAlias it is the HostName, with the alias's port.
        let mut other = pc840();
        other.host_key_alias = None;
        other.port = Some(2222);
        other.user = None;
        let t = Target::new("pc840", 22, "me")
            .unwrap()
            .via(Some(ConfigAlias::of(&other)));
        assert_eq!(t.known_hosts_name(), "[pc-840g8.local]:2222");
        assert_eq!(t.ssh_target(), "me@pc840");
        let args = ssh_args(&t, &SignIn::Key, Path::new("/kh"), "true");
        assert!(args.windows(2).any(|w| w[0] == "-l" && w[1] == "me"));
        assert!(!args.iter().any(|a| a == "-p"));
    }

    #[test]
    fn key_test_failures_are_named() {
        assert_eq!(
            key_test_result("alex@pc-840g8.local: Permission denied (publickey)."),
            KeyTest::Denied
        );
        assert_eq!(
            key_test_result("ssh: connect to host box port 22: Operation timed out"),
            KeyTest::Timeout
        );
        assert_eq!(
            key_test_result("ssh: connect to host box port 22: Connection timed out"),
            KeyTest::Timeout
        );
        assert_eq!(
            key_test_result("ssh: Could not resolve hostname box: nodename nor servname"),
            KeyTest::Unreachable
        );
        assert_eq!(
            key_test_result("Host key verification failed."),
            KeyTest::HostKeyChanged
        );
    }

    #[test]
    fn target_refuses_injection_and_names_the_port() {
        assert!(Target::new("-oProxyCommand=x", 22, "me").is_err());
        assert!(Target::new("box", 22, "me x").is_err());
        assert!(Target::new("box", 22, "me@x").is_err());
        assert!(Target::new("box", 0, "me").is_err());
        let t = Target::new(" box.lan ", 2222, "me").unwrap();
        assert_eq!(t.known_hosts_name(), "[box.lan]:2222");
        assert_eq!(t.ssh_target(), "me@box.lan");
        assert_eq!(
            Target::new("box", 22, "me").unwrap().known_hosts_name(),
            "box"
        );
    }

    #[test]
    fn keyscan_prefers_ed25519_and_fingerprints_like_ssh() {
        let out =
            format!("# box:22 SSH-2.0\nbox ssh-rsa AAAAB3NzaC1yc2E=\nbox ssh-ed25519 {KEY}\n");
        let key = parse_keyscan(&out).unwrap();
        assert_eq!(key.algorithm, "ssh-ed25519");
        assert!(key.fingerprint.starts_with("SHA256:"));
        assert!(!key.fingerprint.ends_with('='));
        assert_eq!(parse_keyscan("# only comments\n"), None);
    }

    #[test]
    fn known_hosts_tells_known_unknown_and_changed() {
        let key = host_key(KEY);
        let other =
            host_key("AAAAC3NzaC1lZDI1NTE5AAAAIBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB");
        let text = format!("other ssh-ed25519 {KEY}\nbox,10.0.0.9 ssh-ed25519 {KEY}\n");
        assert_eq!(known_state(&text, "box", &key), KnownState::Known);
        assert_eq!(known_state(&text, "box", &other), KnownState::Changed);
        assert_eq!(known_state(&text, "[box]:2222", &key), KnownState::Unknown);
        assert_eq!(known_state("", "box", &key), KnownState::Unknown);
    }

    #[test]
    fn keygen_output_tells_known_and_changed_for_hashed_entries() {
        let key = host_key(KEY);
        let known = format!("# Host box found: line 1\n|1|c2FsdA==|aGFzaA== ssh-ed25519 {KEY}\n");
        assert_eq!(keygen_found_state(&known, &key), KnownState::Known);
        let changed = "|1|c2FsdA==|aGFzaA== ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBBB\n";
        assert_eq!(keygen_found_state(changed, &key), KnownState::Changed);
        let revoked = format!("@revoked |1|c2FsdA==|aGFzaA== ssh-ed25519 {KEY}\n");
        assert_eq!(keygen_found_state(&revoked, &key), KnownState::Unknown);
        assert_eq!(keygen_found_state("", &key), KnownState::Unknown);
    }

    #[test]
    fn askpass_serves_remote_passwords_only() {
        assert!(askpass_allowed("remote-password:box"));
        assert!(askpass_allowed("remote-password-once:box"));
        assert!(!askpass_allowed("forge-token:github"));
        assert!(!askpass_allowed(""));
    }

    #[test]
    fn report_names_each_missing_piece() {
        let r = parse_report(
            "os=Linux x86_64\ngit=/usr/bin/git\nagent.claude=/usr/bin/claude\nlogin.claude=yes\n",
            RemoteShell::Posix,
        );
        assert!(r.missing.is_empty());
        assert_eq!(r.ready_agents(), vec![Agent::Claude]);
        // Installed but signed out is no usable agent.
        let r = parse_report(
            "os=Linux aarch64\ngit=\nagent.gemini=/bin/gemini\nlogin.gemini=no\n",
            RemoteShell::Posix,
        );
        assert_eq!(r.missing, vec![Missing::Git, Missing::NoAgent]);
        let r = parse_report(
            "os=Darwin arm64\ngit=/usr/bin/git\nlogin.claude=unknown\n",
            RemoteShell::Posix,
        );
        assert_eq!(r.missing, vec![Missing::NoAgent]);
        assert_eq!(
            parse_report("", RemoteShell::Posix).missing[0],
            Missing::UnsupportedOs
        );
        assert_eq!(
            parse_report("os=FreeBSD amd64\n", RemoteShell::Posix).missing[0],
            Missing::UnsupportedOs
        );
    }

    /// #957: every agent is reported with its install, login and version; several can be ready.
    #[test]
    fn report_lists_every_agent() {
        let out = "os=Linux x86_64\ncores=16\ngit=/usr/bin/git\n\
agent.claude=/home/me/.local/bin/claude\nversion.claude=2.1.3 (Claude Code)\nlogin.claude=yes\n\
agent.codex=/usr/local/bin/codex\nversion.codex=codex-cli 0.60.0\nlogin.codex=unknown\n\
agent.gemini=/usr/bin/gemini\nversion.gemini=0.17.0\nlogin.gemini=no\n";
        let r = parse_report(out, RemoteShell::Posix);
        assert_eq!(r.cores, Some(16));
        assert!(r.missing.is_empty());
        assert_eq!(r.ready_agents(), vec![Agent::Claude, Agent::Codex]);
        let gemini = r.agents.iter().find(|a| a.agent == Agent::Gemini).unwrap();
        assert!(gemini.installed && !gemini.ready);
        assert_eq!(gemini.login, Login::No);
        assert_eq!(gemini.version.as_deref(), Some("0.17.0"));
        // A version without the program is ignored; the list always names all three.
        let r = parse_report("os=Linux x86_64\nversion.claude=1\n", RemoteShell::Posix);
        assert_eq!(r.agents.len(), Agent::ALL.len());
        assert!(r.agents.iter().all(|a| !a.installed && a.version.is_none()));
        assert_eq!(r.cores, None);
    }

    /// #994: a login the agent calls dead behind a good status is `expired`, not ready, and the
    /// wire spelling reaches the app.
    #[test]
    fn an_expired_login_is_reported_and_not_ready() {
        let out = "os=Windows x86_64\r\ncores=8\r\ngit=C:\\git.exe\r\n\
agent.claude=C:\\claude.exe\r\nversion.claude=2.1.0\r\nlogin.claude=yes\r\n\
agent.codex=C:\\codex.cmd\r\nversion.codex=codex-cli 0.169.0\r\nlogin.codex=expired\r\n\
agent.gemini=\r\nlogin.gemini=no\r\n";
        let r = parse_report(out, RemoteShell::PowerShell);
        let codex = r.agents.iter().find(|a| a.agent == Agent::Codex).unwrap();
        assert_eq!(codex.login, Login::Expired);
        assert!(codex.installed && !codex.ready);
        assert_eq!(r.ready_agents(), vec![Agent::Claude]);
        assert_eq!(
            serde_json::to_value(codex).unwrap()["login"],
            serde_json::json!("expired")
        );
        // Only one agent, and its login is dead: nothing is ready there.
        let only =
            "os=Linux x86_64\ngit=/usr/bin/git\nagent.codex=/usr/bin/codex\nlogin.codex=expired\n";
        assert_eq!(
            parse_report(only, RemoteShell::Posix).missing,
            vec![Missing::NoAgent]
        );
    }

    /// #958: the PowerShell check reports the same lines; Windows is a supported system.
    #[test]
    fn windows_report_is_parsed() {
        let out = "os=Windows x86_64\r\ncores=8\r\ngit=C:\\Program Files\\Git\\cmd\\git.exe\r\n\
agent.claude=C:\\Users\\me\\.local\\bin\\claude.exe\r\nversion.claude=2.0.0 (Claude Code)\r\nlogin.claude=yes\r\n\
agent.codex=C:\\Users\\me\\AppData\\Roaming\\npm\\codex.ps1\r\nversion.codex=codex-cli 0.5\r\nlogin.codex=yes\r\n\
agent.gemini=\r\nlogin.gemini=no\r\n";
        let r = parse_report(out, RemoteShell::PowerShell);
        assert_eq!(r.os, "Windows x86_64");
        assert_eq!(r.shell, RemoteShell::PowerShell);
        assert!(r.missing.is_empty(), "{:?}", r.missing);
        assert_eq!(r.ready_agents(), vec![Agent::Claude, Agent::Codex]);
        assert_eq!(r.agents[0].version.as_deref(), Some("2.0.0 (Claude Code)"));
    }

    /// #958: one probe tells sh, PowerShell and cmd apart (their real outputs).
    #[test]
    fn the_shell_probe_tells_the_shells_apart() {
        assert_eq!(
            parse_shell("gitoodo-shell %OS%\n"),
            Some(RemoteShell::Posix)
        );
        assert_eq!(
            parse_shell("gitoodo-shell\r\n%OS%\r\nDesktop\r\n"),
            Some(RemoteShell::PowerShell)
        );
        assert_eq!(
            parse_shell("gitoodo-shell\n%OS%\nCore\n"),
            Some(RemoteShell::PowerShell)
        );
        assert_eq!(
            parse_shell("gitoodo-shell Windows_NT $PSEdition\r\n"),
            Some(RemoteShell::Cmd)
        );
        assert_eq!(parse_shell("Welcome!\n"), None);
        assert!(!SHELL_PROBE.contains(['\'', '"', ';', '|', '&']));
    }

    /// hpbox (#2251): the Windows check tested `"$HOME\"` for agents without a login file and so
    /// reported Antigravity as signed in on a machine nobody had signed in on.
    #[test]
    fn the_windows_check_never_takes_the_home_folder_for_a_login() {
        let script = check_script_powershell();
        assert!(!script.contains("\"$HOME\\\""), "{script}");
        assert!(script.contains(
            "$HOME\\.gemini\\antigravity-cli\\antigravity-oauth-token\" -PathType Leaf){'login.antigravity=yes'}else{'login.antigravity=unknown'}"
        ));
    }

    /// #958: Windows commands are PowerShell, encoded so cmd and PowerShell start them alike.
    #[test]
    fn windows_commands_are_encoded_powershell() {
        let posix = check_command(RemoteShell::Posix);
        assert!(posix.contains("uname -sm") && posix.contains("command -v codex"));
        for shell in [RemoteShell::PowerShell, RemoteShell::Cmd] {
            let command = check_command(shell);
            let encoded = command
                .strip_prefix(
                    "powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand ",
                )
                .unwrap();
            assert!(!encoded.contains([' ', '"', '\'', '%', '$']));
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .unwrap();
            let units: Vec<u16> = bytes
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let script = String::from_utf16(&units).unwrap();
            assert!(script.starts_with("$ProgressPreference='SilentlyContinue'; "));
            assert!(script.contains("\"os=Windows $m\""));
            for agent in Agent::ALL {
                assert!(
                    script.contains(&format!("agent.{}=", agent.id())),
                    "{agent:?}"
                );
                assert!(
                    script.contains(&format!("login.{}=", agent.id())),
                    "{agent:?}"
                );
            }
        }
        // The public key goes in as a literal; a quote cannot end it.
        let key = install_key_powershell("ssh-ed25519 AAAA me's key");
        assert!(key.starts_with("$k='ssh-ed25519 AAAA me''s key'; "));
        assert!(key.contains("administrators_authorized_keys"));
    }

    /// #958: a failure after a working connection is the command's, never "unreachable".
    #[test]
    fn a_failed_command_is_not_an_unreachable_machine() {
        let parse_error = "At line:1 char:3\r\n+ if [ -f ~/x ]; then\r\n\
    + CategoryInfo          : ParserError: (:) [], ParentContainsErrorRecordException\r\n\
    + FullyQualifiedErrorId : MissingOpenParenthesisInIfStatement\r\n";
        let e = classify_exit(Some(1), parse_error);
        assert_eq!(e.kind, RemoteErrorKind::CommandFailed);
        assert!(e.message.contains("MissingOpenParenthesisInIfStatement"));
        assert_eq!(
            classify_exit(
                Some(SSH_FAILED),
                "connect to host box port 22: Connection refused"
            )
            .kind,
            RemoteErrorKind::Unreachable
        );
        assert_eq!(
            classify_exit(Some(SSH_FAILED), "me@box: Permission denied (publickey).").kind,
            RemoteErrorKind::AuthFailed
        );
        assert_eq!(
            classify_exit(Some(127), "").kind,
            RemoteErrorKind::CommandFailed
        );
    }

    #[test]
    fn ssh_failures_are_named() {
        let c = classify(
            "@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@\nHost key verification failed.",
        );
        assert_eq!(c.kind, RemoteErrorKind::HostKeyChanged);
        assert_eq!(
            classify("me@box: Permission denied (publickey,password).").kind,
            RemoteErrorKind::AuthFailed
        );
        assert_eq!(
            classify("connect to host box port 22: Connection refused").kind,
            RemoteErrorKind::Unreachable
        );
    }

    /// Contract tests against a fake SSH server: scripts standing in for `ssh`, `ssh-keyscan` and
    /// `ssh-keygen` that behave like a host accepting one password and the keys it was given.
    #[cfg(unix)]
    mod server {
        use super::super::*;
        use super::KEY;
        use std::os::unix::fs::PermissionsExt;

        const PASSWORD: &str = "correct horse battery";

        fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        struct Server {
            dir: tempfile::TempDir,
            tools: RemoteTools,
            askpass: PathBuf,
        }

        impl Server {
            /// `served_key` is the host key the server presents.
            fn new(served_key: &str) -> Self {
                let dir = tempfile::tempdir().unwrap();
                let d = dir.path().display().to_string();
                let keyscan = script(
                    dir.path(),
                    "ssh-keyscan",
                    &format!(
                        "echo \"$@\" >> \"{d}/keyscan.log\"\necho '# box SSH-2.0-Fake'\nfor h in \"$@\"; do :; done\necho \"$h ssh-ed25519 {served_key}\""
                    ),
                );
                // The fake server: logs its argv, enforces the trusted host key, accepts the
                // password through askpass only, and keys found in its authorized_keys.
                let ssh = script(
                    dir.path(),
                    "ssh",
                    &format!(
                        r#"echo "$@" >> "{d}/argv.log"
for a in "$@"; do case "$a" in UserKnownHostsFile=*) kh="${{a#UserKnownHostsFile=}}";; esac; cmd="$a"; done
grep -q "ssh-ed25519 {served_key}" "$kh" 2>/dev/null || {{ echo 'Host key verification failed.' >&2; exit 255; }}
case "$*" in
  *PubkeyAuthentication=no*)
    [ "$SSH_ASKPASS_REQUIRE" = force ] || exit 255
    [ "$("$SSH_ASKPASS")" = "{PASSWORD}" ] || {{ echo 'me@box: Permission denied (password).' >&2; exit 255; }} ;;
  *)
    [ -s "{d}/authorized_keys" ] || {{ echo 'me@box: Permission denied (publickey).' >&2; exit 255; }} ;;
esac
case "$cmd" in
  umask*) cat >> "{d}/authorized_keys" ;;
  exit) : ;;
  "echo gitoodo-shell"*) echo 'gitoodo-shell %OS%' ;;
  *) printf 'os=Linux x86_64\ngit=/usr/bin/git\nagent.claude=\nlogin.claude=no\n' ;;
esac"#
                    ),
                );
                let keygen = script(
                    dir.path(),
                    "ssh-keygen",
                    r#"for f in "$@"; do :; done
echo "ssh-ed25519 AAAAgenerated gitoodo" > "$f.pub"; : > "$f""#,
                );
                // Stand-in for the app's askpass helper: the "keychain" maps account → password.
                let askpass = script(
                    dir.path(),
                    "askpass",
                    &format!(
                        "[ \"${ASKPASS_ACCOUNT_ENV}\" = remote-password-once:box ] && echo '{PASSWORD}'"
                    ),
                );
                let tools = RemoteTools {
                    ssh: ssh.display().to_string(),
                    keyscan: keyscan.display().to_string(),
                    keygen: keygen.display().to_string(),
                };
                Self {
                    dir,
                    tools,
                    askpass,
                }
            }

            fn known_hosts(&self) -> PathBuf {
                self.dir.path().join("known_hosts")
            }

            fn password(&self, account: &str) -> SignIn {
                SignIn::Password {
                    helper: self.askpass.clone(),
                    account: account.into(),
                }
            }

            fn argv(&self) -> String {
                std::fs::read_to_string(self.dir.path().join("argv.log")).unwrap_or_default()
            }
        }

        fn target() -> Target {
            Target::new("box", 22, "me").unwrap()
        }

        #[tokio::test]
        async fn first_contact_needs_confirmation_then_is_known() {
            let server = Server::new(KEY);
            let kh = server.known_hosts();
            let (key, state) = scan(&server.tools, &target(), &kh).await.unwrap();
            assert_eq!(state, KnownState::Unknown);
            // Without trusting, ssh refuses the host.
            let err = check(&server.tools, &target(), &SignIn::Key, &kh)
                .await
                .unwrap_err();
            assert_eq!(err.kind, RemoteErrorKind::HostKeyChanged);
            let wrong = trust(&target(), &key, "SHA256:other", &kh).unwrap_err();
            assert_eq!(wrong.kind, RemoteErrorKind::HostKeyUnconfirmed);
            trust(&target(), &key, &key.fingerprint, &kh).unwrap();
            let (_, state) = scan(&server.tools, &target(), &kh).await.unwrap();
            assert_eq!(state, KnownState::Known);
        }

        #[tokio::test]
        async fn changed_host_key_blocks_the_flow() {
            let kh_dir = tempfile::tempdir().unwrap();
            let kh = kh_dir.path().join("known_hosts");
            std::fs::write(&kh, format!("box ssh-ed25519 {KEY}\n")).unwrap();
            let server =
                Server::new("AAAAC3NzaC1lZDI1NTE5AAAAIBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB");
            let (key, state) = scan(&server.tools, &target(), &kh).await.unwrap();
            assert_eq!(state, KnownState::Changed);
            let err = trust(&target(), &key, &key.fingerprint, &kh).unwrap_err();
            assert_eq!(err.kind, RemoteErrorKind::HostKeyChanged);
            let err = check(&server.tools, &target(), &SignIn::Key, &kh)
                .await
                .unwrap_err();
            assert_eq!(err.kind, RemoteErrorKind::HostKeyChanged);
        }

        #[tokio::test]
        async fn hashed_known_hosts_entries_are_recognised() {
            let server = Server::new(KEY);
            let kh = server.known_hosts();
            std::fs::write(&kh, "|1|c2FsdA==|aGFzaA== ssh-ed25519 whatever\n").unwrap();
            // Stand-in for `ssh-keygen -F`: it finds the hashed entry and prints it unhashed.
            let found = script(
                server.dir.path(),
                "ssh-keygen-find",
                &format!(
                    "echo '# Host box found: line 1'\necho '|1|c2FsdA==|aGFzaA== ssh-ed25519 {KEY}'"
                ),
            );
            let mut tools = server.tools.clone();
            tools.keygen = found.display().to_string();
            let (_, state) = scan(&tools, &target(), &kh).await.unwrap();
            assert_eq!(state, KnownState::Known);
            // A tool that finds nothing leaves the host unknown.
            tools.keygen = script(server.dir.path(), "ssh-keygen-none", "exit 1")
                .display()
                .to_string();
            let (_, state) = scan(&tools, &target(), &kh).await.unwrap();
            assert_eq!(state, KnownState::Unknown);
        }

        async fn trusted(server: &Server) -> PathBuf {
            let kh = server.known_hosts();
            let (key, _) = scan(&server.tools, &target(), &kh).await.unwrap();
            trust(&target(), &key, &key.fingerprint, &kh).unwrap();
            kh
        }

        #[tokio::test]
        async fn password_once_installs_a_key_and_never_shows_the_password() {
            let server = Server::new(KEY);
            let kh = trusted(&server).await;
            let ssh_dir = server.dir.path().join("dot-ssh");
            // No key yet: one is generated.
            let public = local_public_key(&server.tools, &ssh_dir).await.unwrap();
            assert!(public.starts_with("ssh-ed25519 AAAAgenerated"));
            let wrong = server.password("remote-password-once:other");
            let err = install_key(&server.tools, &target(), &wrong, &kh, &public)
                .await
                .unwrap_err();
            assert_eq!(err.kind, RemoteErrorKind::AuthFailed);
            assert!(!err.message.contains(PASSWORD));
            let once = server.password(&transient_password_account("box"));
            install_key(&server.tools, &target(), &once, &kh, &public)
                .await
                .unwrap();
            // Later connections use the key.
            let report = check(&server.tools, &target(), &SignIn::Key, &kh)
                .await
                .unwrap();
            assert_eq!(report.missing, vec![Missing::NoAgent]);
            assert_eq!(report.shell, RemoteShell::Posix);
            assert!(!server.argv().contains(PASSWORD));
            assert!(server.argv().contains("BatchMode=yes"));
        }

        #[tokio::test]
        async fn alias_host_keys_are_scanned_at_the_host_name_and_kept_under_host_key_alias() {
            let server = Server::new(KEY);
            let kh = server.known_hosts();
            let t = Target::new("pc840", 22, "alex")
                .unwrap()
                .via(Some(ConfigAlias::of(&super::pc840())));
            let (key, state) = scan(&server.tools, &t, &kh).await.unwrap();
            assert_eq!(state, KnownState::Unknown);
            let scanned = std::fs::read_to_string(server.dir.path().join("keyscan.log")).unwrap();
            assert!(
                scanned.trim_end().ends_with("-- pc-840g8.local"),
                "{scanned}"
            );
            trust(&t, &key, &key.fingerprint, &kh).unwrap();
            let text = std::fs::read_to_string(&kh).unwrap();
            assert!(text.starts_with("pc840 ssh-ed25519 "), "{text}");
            let (_, state) = scan(&server.tools, &t, &kh).await.unwrap();
            assert_eq!(state, KnownState::Known);
        }

        #[tokio::test]
        async fn the_key_test_saves_nothing_and_tells_works_from_denied() {
            let server = Server::new(KEY);
            let kh = server.known_hosts();
            let (key, _) = scan(&server.tools, &target(), &kh).await.unwrap();
            // Not trusted yet: the test trusts the scanned key in a copy only.
            let (result, message) = key_test(&server.tools, &target(), &key, &kh).await;
            assert_eq!(result, KeyTest::Denied, "{message}");
            assert!(!kh.exists(), "known_hosts stays untouched");
            assert!(server.argv().contains("BatchMode=yes"));
            assert!(server.argv().contains("ConnectTimeout=5"));
            std::fs::write(
                server.dir.path().join("authorized_keys"),
                "ssh-ed25519 AAAA\n",
            )
            .unwrap();
            let (result, _) = key_test(&server.tools, &target(), &key, &kh).await;
            assert_eq!(result, KeyTest::Works);
            // A key the server does not present fails the host check, not the sign-in.
            let other = super::host_key("AAAAC3NzaC1lZDI1NTE5AAAAIBBB");
            let (result, _) = key_test(&server.tools, &target(), &other, &kh).await;
            assert_eq!(result, KeyTest::HostKeyChanged);
        }

        #[tokio::test]
        async fn kept_password_signs_in_through_askpass_only() {
            let server = Server::new(KEY);
            let kh = trusted(&server).await;
            // Key sign-in fails: the server knows no key.
            let err = check(&server.tools, &target(), &SignIn::Key, &kh)
                .await
                .unwrap_err();
            assert_eq!(err.kind, RemoteErrorKind::AuthFailed);
            let password = server.password(&transient_password_account("box"));
            assert!(password.env().iter().all(|(_, v)| !v.contains(PASSWORD)));
            let report = check(&server.tools, &target(), &password, &kh)
                .await
                .unwrap();
            assert_eq!(report.os, "Linux x86_64");
            assert!(!server.argv().contains(PASSWORD));
        }
    }
}
