//! Files for worker machines (`docs/orchestrator/satellites.md`, "Files for worker machines"):
//! folders and files of this computer's home folder that the person chose, kept at the same
//! place below the home folder of every worker machine that takes this computer's setup along,
//! so a path such as `~/.config/tool/access.env` that the agents' instructions name resolves
//! there too.
//!
//! - The list is the person's own (`Config::satellite_files`, `~/…` paths); it starts empty and
//!   [`offer::suggest`] only proposes what the agents' instruction files and skills name.
//! - [`offer`] is this computer's side: the files of the list with their sizes and hashes, and
//!   what stays here and why ([`Guard`], the limits below).
//! - [`place`] is the worker machine's side: each file written readable for the user only, a
//!   record of what Gitoodo placed, so only those copies are ever replaced or removed; a file of
//!   the machine's own at the same place is a conflict, never overwritten.
//!
//! The content travels only over the satellite connection ([`crate::dispatcher_rpc::Request`]
//! `FilesSync`, `FilesBlob`, `FilesDrop`), in parts of [`PART`] bytes; only files whose hash
//! differs there are sent. Nothing here puts a file's content into a log, an error text, a
//! status or a prompt: they name paths, sizes, hashes and states only.

pub mod offer;
pub mod place;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Most paths in the list.
pub const MAX_ENTRIES: usize = 64;
/// Largest file that goes along.
pub const MAX_FILE: u64 = 1024 * 1024;
/// Most bytes that go along in all.
pub const MAX_TOTAL: u64 = 16 * 1024 * 1024;
/// Most files that go along in all.
pub const MAX_FILES: usize = 500;
/// Deepest folder level read below a chosen folder.
pub const MAX_DEPTH: usize = 8;
/// Longest path in the list, in bytes.
pub const MAX_PATH: usize = 1024;
/// Raw bytes per `FilesBlob` part; as base64 inside one request line it stays well below
/// `service_rpc::MAX_REQUEST`.
pub const PART: usize = crate::carry::BLOB_PART;

/// Days without contact of a main host after which a worker machine removes the copies
/// Gitoodo placed for it (unchanged ones only, as on removal).
pub const EXPIRY_DAYS: u64 = 30;

/// [`EXPIRY_DAYS`] in seconds.
pub const EXPIRY_SECS: i64 = 30 * 24 * 60 * 60;

/// The home-relative part of a list entry (`~/a/b` → `a/b`).
#[must_use]
pub fn rel_of(entry: &str) -> &str {
    entry.strip_prefix("~/").unwrap_or(entry)
}

/// `rel` (`/`-separated) below `home`, one part at a time so every system reads it alike.
#[must_use]
pub fn home_path(home: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .filter(|p| !p.is_empty())
        .fold(home.to_path_buf(), |path, part| path.join(part))
}

/// `path` below `home` as a `/`-separated relative path; `None` outside it or for `home`
/// itself.
#[must_use]
pub fn rel_below(path: &Path, home: &Path) -> Option<String> {
    let rel = path.strip_prefix(home).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether `rel` is a plain relative path below the home folder: no `..`, `.`, empty part,
/// drive, backslash or NUL, at most [`MAX_PATH`] bytes.
#[must_use]
pub fn valid_rel(rel: &str) -> bool {
    !rel.is_empty()
        && rel.len() <= MAX_PATH
        && !rel.starts_with('/')
        && !rel.contains('\\')
        && !rel.contains('\0')
        && !rel.contains(':')
        && rel
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// The list as it is stored: `~/…` paths with `/`, no trailing slash, each once.
///
/// # Errors
/// A path that is not below the home folder (`~/…`), the home folder itself, one in an SSH
/// folder, or more than [`MAX_ENTRIES`].
pub fn normalize(paths: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in paths {
        let text = raw.trim().replace('\\', "/");
        let shown: String = text.chars().take(80).collect();
        let rel = text
            .strip_prefix("~/")
            .or_else(|| text.strip_prefix("$HOME/"))
            .ok_or_else(|| format!("`{shown}` must be a path below the home folder (`~/…`)"))?;
        let rel = rel.trim_end_matches('/');
        if !valid_rel(rel) {
            return Err(format!("`{shown}` is no usable path below the home folder"));
        }
        if rel.split('/').any(|p| p.eq_ignore_ascii_case(".ssh")) {
            return Err(format!(
                "`{shown}` is in an SSH folder; SSH files never leave this computer"
            ));
        }
        let entry = format!("~/{rel}");
        if !out.contains(&entry) {
            out.push(entry);
        }
    }
    if out.len() > MAX_ENTRIES {
        return Err(format!("at most {MAX_ENTRIES} paths"));
    }
    Ok(out)
}

/// The places below the home folder that never go along and are never written on a worker
/// machine: SSH folders, Gitoodo's own folders, and the agents' sign-in files that the sign-in
/// transfer (`agent::login_transfer`) handles itself, with its markers and backups.
const GUARDED: &[&str] = &[
    ".claude/.credentials.json",
    ".claude.json",
    ".codex/auth.json",
    ".gemini/oauth_creds.json",
    ".gemini/settings.json",
    ".gemini/antigravity-cli",
    ".local/share/opencode/auth.json",
    ".pi/agent/auth.json",
];

/// What never goes along and is never written ([`GUARDED`] and the folders of this process).
#[derive(Debug, Clone)]
pub struct Guard {
    /// Lower-case, `/`-separated absolute paths.
    refused: Vec<String>,
}

fn key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

impl Guard {
    /// The fixed places below `home` and `extra` (absolute folders or files).
    #[must_use]
    pub fn new(home: &Path, extra: &[PathBuf]) -> Self {
        use crate::agent::login_transfer as lt;
        let mut refused: Vec<String> = GUARDED.iter().map(|r| key(&home_path(home, r))).collect();
        for (dir, file) in [
            (".codex", lt::CODEX_MARKER),
            (".codex", lt::CODEX_BACKUP),
            (".gemini", lt::GEMINI_MARKER),
            (".gemini", lt::GEMINI_BACKUP),
            (".gemini", lt::GEMINI_SETTINGS_MARKER),
        ] {
            refused.push(key(&home_path(home, dir).join(file)));
        }
        refused.extend(extra.iter().map(|p| key(p)));
        refused.sort();
        refused.dedup();
        Self { refused }
    }

    /// This process's guard: the fixed places, Gitoodo's state, config and log folders, and the
    /// agents' sign-in places where their variables move them.
    #[must_use]
    pub fn here(home: &Path) -> Self {
        use crate::agent::login_transfer as lt;
        let mut extra: Vec<PathBuf> = Vec::new();
        extra.extend(crate::paths::state_dir().ok());
        extra.extend(crate::paths::config_dir().ok());
        extra.extend(crate::paths::log_dir().ok());
        if let Some(codex) = lt::codex_home() {
            for name in ["auth.json", lt::CODEX_MARKER, lt::CODEX_BACKUP] {
                extra.push(codex.join(name));
            }
        }
        if let Some(gemini) = lt::gemini_home() {
            for name in [
                "oauth_creds.json",
                "settings.json",
                lt::GEMINI_MARKER,
                lt::GEMINI_BACKUP,
                lt::GEMINI_SETTINGS_MARKER,
            ] {
                extra.push(gemini.join(name));
            }
        }
        extra.extend(crate::agent::claude_trust::config_file());
        if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
            extra.push(PathBuf::from(dir).join(".credentials.json"));
        }
        extra.extend(crate::agent::antigravity_login::home());
        Self::new(home, &extra)
    }

    /// Whether `path` is or lies in a guarded place, or in an SSH folder.
    #[must_use]
    pub fn refuses(&self, path: &Path) -> bool {
        let k = key(path);
        if k.split('/').any(|p| p == ".ssh") {
            return true;
        }
        self.refused
            .iter()
            .any(|r| k == *r || k.starts_with(&format!("{r}/")))
    }
}

/// One file the worker machine is to hold: its path below the home folder, the SHA-256 of its
/// content and its size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub rel: String,
    pub sha256: String,
    pub size: u64,
}

/// Where one file stands on a worker machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// The machine holds this computer's content.
    Synced,
    /// The content still has to go there.
    Pending,
    /// It could not be placed ([`Reason`]).
    Failed,
    /// Something of the machine's own is at the place; it is left alone.
    Conflict,
}

/// Why a file does not go along, could not be placed or is in conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Gitoodo's own folder, an agent's sign-in file or an SSH folder (here or there).
    Guarded,
    /// The machine has a file of its own there, which Gitoodo did not place.
    OwnFile,
    /// The copy Gitoodo placed there was changed on the machine.
    ChangedThere,
    /// Something other than a plain file is there (a folder, a link), or a file where a folder
    /// is needed.
    NotAFile,
    /// A folder on the way there is a link that leads out of the home folder.
    OutsideHome,
    /// The machine could not write it.
    WriteFailed,
    /// The content arrived damaged.
    Damaged,
    /// Larger than [`MAX_FILE`].
    TooLarge,
    /// Beyond [`MAX_FILES`] or [`MAX_TOTAL`].
    OverLimit,
    /// No plain file: a socket, a device, a pipe.
    NotRegular,
    /// A link to a folder that leads back into a folder on its way: following it would loop.
    LinkLoop,
    /// It could not be read here.
    Unreadable,
    /// The connection broke off while it was sent.
    Transfer,
    /// A reason a newer build knows.
    #[serde(other)]
    Other,
}

/// One file's state on a worker machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileReport {
    pub rel: String,
    pub state: FileState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    /// The system's word for a failed write (an error kind), never content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl FileReport {
    #[must_use]
    pub fn new(rel: &str, state: FileState, reason: Option<Reason>) -> Self {
        Self {
            rel: rel.to_owned(),
            state,
            reason,
            detail: None,
        }
    }
}

/// What a worker machine answers `FilesSync` and the last `FilesBlob` part with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetReport {
    #[serde(default)]
    pub files: Vec<FileReport>,
    /// Copies Gitoodo placed and removed now (no longer in the list).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    /// Copies Gitoodo placed that are no longer in the list but were changed there: left in
    /// place, no longer Gitoodo's. Named at every check until the person dismisses them
    /// (`FilesSync.dismiss`), the path is chosen again or nothing is there any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
}

/// What one worker machine does with the files, for the status and the app.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostStatus {
    /// The machine takes this computer's setup along (its switch), so it gets the files.
    pub on: bool,
    /// When the machine last confirmed its files (seconds since the epoch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
    /// Why the machine could not be brought up to date (paths only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One part of a file's content on the wire (base64). Its debug form names only its length,
/// so a logged request never shows content.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Chunk(String);

impl Chunk {
    /// `bytes` encoded for the wire.
    #[must_use]
    pub fn encode(bytes: &[u8]) -> Self {
        use base64::Engine as _;
        Self(base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    /// The raw bytes; `None` when the part is no base64.
    #[must_use]
    pub fn decode(&self) -> Option<Vec<u8>> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(self.0.as_bytes())
            .ok()
    }
}

impl std::fmt::Debug for Chunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Chunk({} chars)", self.0.len())
    }
}

/// SHA-256 of `bytes`, lower-case hex.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    crate::carry::sha256_hex(bytes)
}

/// Whether `text` looks like a SHA-256 in lower-case hex.
#[must_use]
pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
