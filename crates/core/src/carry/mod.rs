//! "Carry my setup" (`docs/orchestrator/satellites.md`, "Your own setup on worker machines"):
//! what a person's workers rely on, found on this computer, taken to a worker machine and used
//! there only by Gitoodo's workers.
//!
//! Nothing here names a particular tool. The setup is what this computer's configuration points
//! at: the global git hooks (`core.hooksPath`, `hook.<name>.*`, `init.templateDir`), each agent's
//! user-level instructions and hooks, and the files those reference (scripts under the home
//! folder, the scripts a hook calls by name from a folder of the person's `PATH`). Each part is
//! looked up in the agents' and git's own configuration ([`discover`]).
//!
//! - [`safety`] decides what may travel as a file: text only, below a size cap, inside the home
//!   folder, and nothing that looks like a credential.
//! - [`refs`] reads references out of texts: home paths, command words, sourced files,
//!   variables.
//! - [`login_env`] finds the credential variables a service's environment lacks where a fresh
//!   sign-in sets them (login shell, Windows registry).
//! - [`credentials`] finds the credentials the carried texts reference (variables they read,
//!   env files they source, CLI logins they call) by name; their values travel apart from the
//!   files ([`Discovered::values`]) and are stored in the worker machine's system store
//!   ([`vault`]).
//! - [`overlay`] is the worker machine's side: the carried tree under Gitoodo's state folder,
//!   rewritten to that machine's paths, and the environment and arguments that apply it to
//!   Gitoodo's workers only.
//!
//! No network here; [`discover`] runs `git config` and, for a referenced CLI login, that CLI's
//! own token command.

pub mod credentials;
pub mod discover;
pub mod lifetime;
pub mod login_env;
pub mod overlay;
pub mod refs;
pub mod revoke;
pub mod safety;
pub mod vault;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Largest file that is carried.
pub const MAX_FILE: u64 = 256 * 1024;
/// Most bytes carried for one computer.
pub const MAX_TOTAL: u64 = 8 * 1024 * 1024;
/// Most files carried for one computer.
pub const MAX_FILES: usize = 400;
/// How many steps of "a carried file references another file" are followed.
pub const MAX_DEPTH: usize = 4;
/// Most files taken from one referenced or configured folder.
pub const MAX_DIR_FILES: usize = 64;
/// Raw bytes per [`crate::dispatcher_rpc::Request::SetupBlob`] part; as base64 inside one request
/// line it stays well below `service_rpc::MAX_REQUEST`.
pub const BLOB_PART: usize = 32 * 1024;
/// Longest credential value that is carried.
pub const MAX_SECRET: usize = 16 * 1024;
/// Longest instructions text handed to an agent as a command-line value (Codex): a Windows
/// command line holds at most 32 767 characters.
pub const MAX_ARG_INSTRUCTIONS: usize = 24 * 1024;
/// The variable a carried script that sources a carried env file finds it under: a private
/// folder per worker, removed when the worker ends ([`overlay`]).
pub const SECRETS_ENV: &str = "GITOODO_CARRIED_SECRETS";

/// One carried file: its path below the home folder (`/` separated), content hash and whether
/// it is a program (executable on the source, or a hook).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct FileEntry {
    pub rel: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exec: bool,
}

/// A config-based git hook (`hook.<name>.command` and its events).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigHook {
    pub name: String,
    pub events: Vec<String>,
    pub command: String,
}

/// The global git setup.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitPart {
    /// `core.hooksPath` below the home folder, as a carried folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hooks_path: Option<String>,
    /// `init.templateDir` below the home folder, as a carried folder (its `hooks` go into new
    /// clones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hooks: Vec<ConfigHook>,
}

/// One agent's user-level setup: its instructions file and the hooks of its settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// The agent's hooks object as in its settings (`event → [matcher groups]`), command hooks
    /// only; `Null` when there are none.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub hooks: serde_json::Value,
}

/// One provider API key carried out-of-band in the credential vault and re-injected into an
/// agent's carried configuration on the worker machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct ProviderKey {
    pub provider: String,
    pub credential_id: String,
}

/// Pi's carried configuration (`~/.pi/agent`): sanitized `models.json` (API keys travel via the
/// credential vault), `settings.json`, and an optional LAN CA certificate (`local-ai-lan.crt`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PiPart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_cert: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provider_keys: Vec<ProviderKey>,
}

/// OpenCode's carried configuration (`~/.config/opencode/opencode.json`), sanitized so provider
/// API keys travel via the credential vault and worker permissions stay under Gitoodo's control.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenCodePart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub provider_keys: Vec<ProviderKey>,
}

/// Why something was not carried, or not used on the worker machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// Looks like a credential or holds one; credentials go as [`CredentialRef`] or not at all.
    Secret,
    /// A program, not a script: it is installed there, never copied.
    Binary,
    TooLarge,
    OutsideHome,
    Unreadable,
    /// Over [`MAX_FILES`] or [`MAX_TOTAL`].
    Limit,
    /// The agent has no way to take it per session without changing its own files.
    AgentUnsupported,
    /// Workers do not load it on this computer either (skills, slash commands, plugins, Codex's
    /// own hooks: workers start lean), so it is not carried.
    NotLoaded,
    /// A private ssh key: it stays on this computer.
    SshKey,
    /// Its interpreter or first command is missing on the worker machine (`missing` names it).
    Interpreter,
    /// The worker machine has its own, which wins.
    OwnWins,
    /// Too long for the agent's command line.
    TooLong,
    /// A CLI login the CLI cannot be given there by a variable: sign in there.
    SignInThere,
    /// A credential variable a carried text reads that is set neither in the dispatcher's
    /// environment nor in the person's login shell (`item` names it, [`login_env`]).
    NotSet,
}

/// One thing not carried or not used, for the list on demand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct Skipped {
    /// The home-relative path, or a short label (`claude: CLAUDE.md`, `gh login`).
    pub item: String,
    pub reason: SkipReason,
    /// The missing interpreter or command ([`SkipReason::Interpreter`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

/// A program the carried setup calls that is installed here, not copied: the worker machine
/// needs its own. `hint` is how it came onto this computer, when that can be read from where it
/// lives (`brew install x`, `npm install -g x`, `pipx install x`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct Program {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// What kind of credential a [`CredentialRef`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    /// A variable a carried script reads, set in this computer's environment.
    Env,
    /// A variable of an env file a carried script sources (`file` names it).
    EnvFile,
    /// A CLI login a carried script calls, handed on as the CLI's own token variable.
    CliLogin,
    /// A provider API key extracted from an agent config (e.g. Pi `models.json`, OpenCode
    /// `opencode.json`); never exported as a shell variable, only re-injected into that agent's
    /// private worker configuration.
    AgentConfig,
}

/// A credential the carried setup references, by name only. Its value is never part of the
/// manifest, a log or the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct CredentialRef {
    /// Stable id: the variable name, prefixed by the file for [`CredentialKind::EnvFile`].
    pub id: String,
    pub kind: CredentialKind,
    /// The variable the worker gets.
    pub env: String,
    /// The env file (home-relative) for [`CredentialKind::EnvFile`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The CLI for [`CredentialKind::CliLogin`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

/// Everything carried from one computer, without file contents or credential values.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// This computer's home folder as written in its files (`/Users/a`, `C:\Users\a`): absolute
    /// references to it are rewritten on the worker machine.
    pub source_home: String,
    pub source_os: String,
    pub files: Vec<FileEntry>,
    /// Folders carried as a whole (home-relative): references below them are rewritten.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dirs: Vec<String>,
    #[serde(default)]
    pub git: GitPart,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude: Option<AgentPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<AgentPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pi: Option<PiPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opencode: Option<OpenCodePart>,
    /// Carried folders of this computer's `PATH`, put in front of the workers' `PATH` there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_dirs: Vec<String>,
    /// Env files the carried scripts source: written per worker from the credentials, never
    /// into the carried tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<Program>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<CredentialRef>,
}

impl Manifest {
    /// The manifest as the JSON that is carried; its SHA-256 is [`Manifest::hash`].
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Content hash of everything carried (files by their hashes): it changes exactly when
    /// something on the worker machine has to change.
    #[must_use]
    pub fn hash(&self) -> String {
        sha256_hex(&self.to_bytes())
    }

    /// The credential variables the carried texts read that are set nowhere here
    /// ([`SkipReason::NotSet`]), switched-off ones left out.
    #[must_use]
    pub fn unset(&self, off: &[String]) -> Vec<String> {
        self.skipped
            .iter()
            .filter(|s| s.reason == SkipReason::NotSet && !off.contains(&s.item))
            .map(|s| s.item.clone())
            .collect()
    }

    /// Whether nothing is carried.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
            && self.git.hooks.is_empty()
            && self.credentials.is_empty()
            && self.claude.as_ref().is_none_or(|c| c.hooks.is_null())
            && self.pi.is_none()
            && self.opencode.is_none()
    }

    /// The credentials with the ids the user switched off removed.
    #[must_use]
    pub fn without_credentials(mut self, off: &[String]) -> Self {
        self.credentials.retain(|c| !off.contains(&c.id));
        self
    }
}

/// What discovery found: the manifest, the file contents by hash and the credential values.
#[derive(Debug, Clone, Default)]
pub struct Discovered {
    pub manifest: Manifest,
    pub blobs: std::collections::BTreeMap<String, Vec<u8>>,
    /// Values of [`Manifest::credentials`], by id; read only when discovery was asked to.
    pub values: Vec<(String, crate::agent::login_transfer::Secret)>,
}

/// One credential value carried to a worker machine
/// ([`crate::dispatcher_rpc::Request::SetupCredentials`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialGrant {
    pub id: String,
    /// Short SHA-256 of the value: the same value is not sent twice.
    pub stamp: String,
    pub secret: crate::agent::login_transfer::Secret,
}

/// A credential a worker machine holds, by stamp only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldCredential {
    pub id: String,
    pub stamp: String,
}

/// What the worker machine did with the carried setup of one computer (reply to
/// `SetupState`/`SetupCommit`): never a value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetReport {
    /// The manifest hash it applied; `None` before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// Whether it applied it with the carried setup winning over its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prefer: bool,
    /// File hashes it holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blobs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<HeldCredential>,
    /// What it does not use (interpreter missing there, its own setup wins).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
    /// Programs of [`Manifest::programs`] it lacks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Where credentials are kept there: `system` (keychain, Credential Manager, Secret
    /// Service) or `file` (readable by the user only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
    /// Short fingerprints of the machine's account name and git e-mail: the main host compares
    /// them with its own to tell a machine of the same person ([`identity`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identity: Vec<String>,
}

impl TargetReport {
    /// Whether the machine holds anything of the source: an applied setup, file contents or
    /// credentials.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.hash.is_some() || !self.blobs.is_empty() || !self.credentials.is_empty()
    }
}

/// What the status shows of the carried setup on one worker machine (no value, no path of a
/// credential's content).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostStatus {
    /// Carried now (the user's choice, or by default for the same person).
    pub on: bool,
    /// The machine's fingerprints match this computer's ([`identity`]).
    #[serde(default)]
    pub same_user: bool,
    /// The machine applied what this computer carries now.
    #[serde(default)]
    pub in_sync: bool,
    /// It holds something of this computer's setup (files or credentials), as its last answer
    /// said: switched off, it goes at the next contact (#1416).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default)]
    pub prefer: bool,
    /// Ids of the credentials it holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<String>,
    /// What it does not use (interpreter missing there, its own wins).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
    /// Programs the carried setup calls that it lacks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Credential variables the carried setup reads that this computer sets nowhere the
    /// dispatcher can find them ([`SkipReason::NotSet`]): they do not go along (#1413).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
    /// Why the last sync failed (no value in it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// SHA-256 as lower-case hex.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The short stamp of a credential value (12 hex digits).
#[must_use]
pub fn stamp(value: &str) -> String {
    sha256_hex(value.as_bytes())[..12].to_owned()
}

/// A machine's identity fingerprints: its account name and its global git e-mail, each lower
/// case and hashed (12 hex digits), so no name or address leaves a machine. Two machines with
/// one of them in common belong to the same person.
#[must_use]
pub fn identity(user: Option<&str>, email: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    for (kind, value) in [("user", user), ("email", email)] {
        if let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) {
            let text = format!("{kind}:{}", v.to_lowercase());
            out.push(sha256_hex(text.as_bytes())[..12].to_owned());
        }
    }
    out
}

/// This machine's [`identity`]: the account name (`USER`/`USERNAME`, without a Windows domain)
/// and `git config --global user.email`.
#[must_use]
pub fn own_identity() -> Vec<String> {
    let user = std::env::var("USER")
        .ok()
        .or_else(crate::paths::account_name)
        .map(|u| u.rsplit('\\').next().unwrap_or(&u).to_owned());
    let email = discover::git_value(&["config", "--global", "--get", "user.email"]);
    identity(user.as_deref(), email.as_deref())
}

/// The folder name of a source computer's carried setup on a worker machine: its main host id
/// ([`crate::dispatcher_rpc::main_host_id`]) with anything but letters, digits, `-` and `_`
/// replaced, at most 64 characters.
#[must_use]
pub fn source_dir_name(source: &str) -> String {
    let name: String = source
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if name.is_empty() {
        "source".to_owned()
    } else {
        name
    }
}

/// Whether `rel` is a safe home-relative path: `/` separated, no `..`, no root, no drive.
#[must_use]
pub fn safe_rel(rel: &str) -> bool {
    !rel.is_empty()
        && rel.len() <= 512
        && !rel.starts_with('/')
        && !rel.contains('\\')
        && !rel.contains(':')
        && rel
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_matches_case_insensitively_and_hides_the_values() {
        let a = identity(Some("Silvio"), Some("A@Example.org"));
        let b = identity(Some("silvi"), Some("a@example.org"));
        assert_eq!(a.len(), 2);
        assert_ne!(a[0], b[0]);
        assert_eq!(a[1], b[1]);
        assert!(a.iter().all(|f| !f.contains("silvio") && f.len() == 12));
    }

    #[test]
    fn unset_credentials_are_named_for_the_status() {
        let skip = |item: &str, reason| Skipped {
            item: item.into(),
            reason,
            missing: None,
        };
        let m = Manifest {
            skipped: vec![
                skip("A_TOKEN", SkipReason::NotSet),
                skip("tea login", SkipReason::SignInThere),
                skip("B_TOKEN", SkipReason::NotSet),
            ],
            ..Manifest::default()
        };
        assert_eq!(m.unset(&[]), vec!["A_TOKEN", "B_TOKEN"]);
        assert_eq!(m.unset(&["B_TOKEN".to_owned()]), vec!["A_TOKEN"]);
    }

    #[test]
    fn relative_paths_stay_below_the_root() {
        assert!(safe_rel(".git-hooks/pre-commit"));
        for bad in ["", "/etc/passwd", "../x", "a/../b", "C:/x", "a\\b", "a//b"] {
            assert!(!safe_rel(bad), "{bad}");
        }
        assert_eq!(source_dir_name("mac-1a2b/../x"), "mac-1a2b____x");
    }
}
