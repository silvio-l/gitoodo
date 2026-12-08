//! Clean-up of what coding-agent runs leave outside the worktree (#971). Each agent keeps data
//! of a run in its own home folder: Claude Code a project folder per working directory with the
//! session transcripts, Codex one session log per run, Gemini CLI a temp and a history folder
//! per project, Antigravity a conversation store and notes per run. Gitoodo never removed them,
//! so they piled up with every worktree.
//!
//! One adapter per agent ([`claude`], [`codex`], [`gemini`], [`antigravity`]) knows its agent's layout and finds
//! the entries that belong to Gitoodo's runs. An entry is Gitoodo's only with proof:
//!
//! * its recorded working directory is exactly a Gitoodo worktree `<root>/<repo>/<n>` (see
//!   [`Scope`]), compared by path components, never by a name prefix, **and**
//! * the run recorded Gitoodo's issue branch `<prefix>/<n>-…` of that worktree, or Gitoodo
//!   recorded the worktree as its own ([`ledger`], from the ownership marker; Antigravity notes
//!   no branch, so only this counts for it).
//!
//! An entry goes only once its worktree folder is gone and no lease holds it (the run may
//! resume while either exists); Gitoodo removes worktrees in the lease sweep, the reconcile
//! round and "Clean up now", and the next round takes the agent data with them. Everything
//! else stays: the user's own sessions in their checkouts or anywhere else, entries without
//! proof, shared files (histories, indexes, settings, the agents' databases and caches),
//! symlinks (never followed out of the agent's folder). Documented in
//! `docs/orchestrator/hygiene.md`.

pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod gemini;
pub mod ledger;
mod scope;

pub use scope::{Scope, Worktree};

use super::AgentKind;
use serde::Serialize;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

/// Where each agent keeps its data on this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Homes {
    /// `~/.claude` or `$CLAUDE_CONFIG_DIR`.
    pub claude: Option<PathBuf>,
    /// `~/.codex` or `$CODEX_HOME`.
    pub codex: Option<PathBuf>,
    /// `~/.gemini` or `$GEMINI_CLI_HOME/.gemini`.
    pub gemini: Option<PathBuf>,
    /// `~/.gemini/antigravity-cli`: Antigravity's conversations.
    pub antigravity: Option<PathBuf>,
}

impl Homes {
    /// The default folders below `home` (`%USERPROFILE%` on Windows, `$HOME` elsewhere).
    #[must_use]
    pub fn in_home(home: &Path) -> Self {
        Self {
            claude: Some(home.join(".claude")),
            codex: Some(home.join(".codex")),
            gemini: Some(home.join(".gemini")),
            antigravity: Some(home.join(".gemini").join("antigravity-cli")),
        }
    }

    /// This process's view: the agents' own variables first, then the home folder. Workers
    /// inherit these variables from the service, so this is where their runs wrote.
    #[must_use]
    pub fn from_env() -> Self {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let mut homes = super::detect::home_dir().map_or_else(Self::default, |h| Self::in_home(&h));
        if let Some(dir) = var("CLAUDE_CONFIG_DIR") {
            homes.claude = Some(dir);
        }
        if let Some(dir) = var("CODEX_HOME") {
            homes.codex = Some(dir);
        }
        if let Some(dir) = var("GEMINI_CLI_HOME") {
            homes.gemini = Some(dir.join(".gemini"));
        }
        homes
    }

    #[must_use]
    pub fn of(&self, agent: AgentKind) -> Option<&Path> {
        match agent {
            AgentKind::ClaudeCode => self.claude.as_deref(),
            AgentKind::Codex => self.codex.as_deref(),
            AgentKind::Gemini => self.gemini.as_deref(),
            AgentKind::Antigravity => self.antigravity.as_deref(),
            // Their session data is not cleaned up by Gitoodo (#1821).
            AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => None,
        }
    }
}

/// The agents in display order.
pub const AGENTS: [AgentKind; 4] = [
    AgentKind::ClaudeCode,
    AgentKind::Codex,
    AgentKind::Gemini,
    AgentKind::Antigravity,
];

/// One file or folder of agent data that belongs to a Gitoodo run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub agent: AgentKind,
    pub path: PathBuf,
    /// The Gitoodo worktree the run worked in.
    pub worktree: PathBuf,
    pub bytes: u64,
}

/// Every entry of Gitoodo's runs, of every agent (present and gone worktrees). Blocking: reads
/// the agents' folders, so callers run it on a background thread.
#[must_use]
pub fn find(homes: &Homes, scope: &Scope) -> Vec<Entry> {
    let mut out = Vec::new();
    if let Some(home) = &homes.claude {
        out.extend(claude::find(home, scope));
    }
    if let Some(home) = &homes.codex {
        out.extend(codex::find(home, scope));
    }
    if let Some(home) = &homes.gemini {
        out.extend(gemini::find(home, scope));
    }
    if let Some(home) = &homes.antigravity {
        out.extend(antigravity::find(home, scope));
    }
    out
}

/// The entries whose worktree is gone and not held by a lease.
#[must_use]
pub fn removable(entries: Vec<Entry>, scope: &Scope) -> Vec<Entry> {
    entries
        .into_iter()
        .filter(|e| {
            scope
                .worktree_of(&e.worktree)
                .is_some_and(|t| scope.removable(&t))
        })
        .collect()
}

/// What a removal did.
#[derive(Debug, Default)]
pub struct Removed {
    pub removed: Vec<Entry>,
    pub errors: Vec<String>,
    /// What Gitoodo's runs still hold after a [`sweep`] (present worktrees, leases, failures).
    pub kept: Vec<Entry>,
}

/// Removes `entries`, each checked again right before: inside its agent's folder, no symlink,
/// worktree still gone and free.
pub fn remove(entries: Vec<Entry>, homes: &Homes, scope: &Scope) -> Removed {
    let mut out = Removed::default();
    for entry in entries {
        match remove_one(&entry, homes, scope) {
            Ok(()) => out.removed.push(entry),
            Err(err) => out.errors.push(err),
        }
    }
    out
}

fn remove_one(entry: &Entry, homes: &Homes, scope: &Scope) -> Result<(), String> {
    let home = homes
        .of(entry.agent)
        .ok_or_else(|| format!("{} has no agent folder", entry.path.display()))?;
    let inside = entry
        .path
        .strip_prefix(home)
        .is_ok_and(|rest| rest.components().count() >= 2);
    if !inside
        || entry
            .path
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(format!(
            "{} is not inside the agent's folder; left alone",
            entry.path.display()
        ));
    }
    let free = scope
        .worktree_of(&entry.worktree)
        .is_some_and(|t| scope.removable(&t));
    if !free {
        return Err(format!(
            "{} belongs to a worktree in use; left alone",
            entry.path.display()
        ));
    }
    let meta = match std::fs::symlink_metadata(&entry.path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("cannot read {}: {e}", entry.path.display())),
    };
    let result = if meta.file_type().is_symlink() {
        return Err(format!("{} is a link; left alone", entry.path.display()));
    } else if meta.is_dir() {
        // Does not follow links inside: a link is removed, never its target.
        std::fs::remove_dir_all(&entry.path)
    } else {
        std::fs::remove_file(&entry.path)
    };
    result.map_err(|e| format!("cannot remove {}: {e}", entry.path.display()))
}

/// Per agent: how many runs (worktrees) and bytes `entries` hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Usage {
    pub agent: AgentKind,
    pub runs: u32,
    pub bytes: u64,
}

/// [`Usage`] of every agent, in [`AGENTS`] order (also the ones without data).
#[must_use]
pub fn usage(entries: &[Entry]) -> Vec<Usage> {
    AGENTS
        .iter()
        .map(|&agent| {
            let mine: Vec<&Entry> = entries.iter().filter(|e| e.agent == agent).collect();
            let mut trees: Vec<&Path> = mine.iter().map(|e| e.worktree.as_path()).collect();
            trees.sort();
            trees.dedup();
            Usage {
                agent,
                runs: u32::try_from(trees.len()).unwrap_or(u32::MAX),
                bytes: mine.iter().map(|e| e.bytes).sum(),
            }
        })
        .collect()
}

/// One clean-up pass on this machine: records Gitoodo's present worktrees in the ledger, finds
/// the agent data of gone ones and removes it (or only lists it with `dry_run`). `keep`: the
/// worktrees of leases and running workers. Blocking.
#[must_use]
pub fn sweep(
    state_dir: &Path,
    root: &Path,
    prefix: &str,
    keep: Vec<PathBuf>,
    homes: &Homes,
    dry_run: bool,
) -> Removed {
    let home = super::detect::home_dir();
    let Some(scope) = Scope::new(root, prefix, home.as_deref()) else {
        return Removed::default();
    };
    let mut known = ledger::load(state_dir);
    for path in scope.present() {
        if !known.contains(&path) {
            known.push(path);
        }
    }
    let scope = scope.knowing(known.clone()).keeping(keep);
    let found = find(homes, &scope);
    let due = removable(found.clone(), &scope);
    if dry_run {
        let kept = found.into_iter().filter(|e| !due.contains(e)).collect();
        return Removed {
            removed: due,
            errors: Vec::new(),
            kept,
        };
    }
    let mut out = remove(due, homes, &scope);
    out.kept = found
        .into_iter()
        .filter(|e| !out.removed.contains(e))
        .collect();
    // A recorded worktree is forgotten once it is gone and its data went (a failure keeps it).
    known.retain(|p| {
        out.kept.iter().any(|e| e.worktree == *p)
            || scope.worktree_of(p).is_some_and(|t| !scope.removable(&t))
    });
    if let Err(err) = ledger::save(state_dir, &known) {
        tracing::debug!(event = "cleanup.agent_ledger", error = %err, "agent worktree ledger not saved");
    }
    out
}

/// What `path` takes on the disk in bytes, without following links: the blocks a file holds
/// (a sparse file counts what it uses, not its length), and a file with several names once.
/// Build folders hold such files: Cargo links every program under `target/debug` to its copy in
/// `deps/`, so summing the lengths counted them twice and reported removals that freed far less.
#[must_use]
pub fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    let mut seen = std::collections::HashSet::new();
    if !meta.is_dir() {
        return on_disk(&meta, &mut seen);
    }
    let mut total = 0_u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(on_disk(&meta, &mut seen));
            }
        }
    }
    total
}

/// The bytes one file holds on the disk; 0 for a further name of a file already counted.
fn on_disk(meta: &std::fs::Metadata, seen: &mut std::collections::HashSet<(u64, u64)>) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if meta.nlink() > 1 && !seen.insert((meta.dev(), meta.ino())) {
            return 0;
        }
        meta.blocks().saturating_mul(512)
    }
    #[cfg(not(unix))]
    {
        let _ = seen;
        meta.len()
    }
}

/// Whether `name` is a real folder or file below `dir` (not a link).
fn real(path: &Path) -> Option<std::fs::Metadata> {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|m| !m.file_type().is_symlink())
}

/// Session ids as the agents write them: UUIDs (hex digits and dashes).
pub(crate) fn is_session_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        && id.bytes().any(|b| b.is_ascii_hexdigit())
}

/// The first `max_lines` lines of a transcript, at most `max_bytes` (a cut last line is
/// dropped). Unreadable files have no lines.
pub(crate) fn head_lines(path: &Path, max_lines: usize, max_bytes: u64) -> Vec<String> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut reader = BufReader::new(file.take(max_bytes));
    let mut out = Vec::new();
    let mut line = Vec::new();
    while out.len() < max_lines {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if line.last() != Some(&b'\n') => break,
            Ok(_) => out.push(String::from_utf8_lossy(&line).into_owned()),
        }
    }
    out
}

/// Real files directly in `dir`.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

/// Entries named exactly `name` or starting with `name` + `sep` in `dir` (session-keyed files).
fn named(dir: &Path, name: &str, sep: Option<char>) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| !e.file_type().is_ok_and(|t| t.is_symlink()))
                .filter(|e| {
                    let file = e.file_name();
                    let file = file.to_string_lossy();
                    file == name
                        || sep.is_some_and(|s| {
                            file.strip_prefix(name)
                                .is_some_and(|rest| rest.starts_with(s))
                        })
                })
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
