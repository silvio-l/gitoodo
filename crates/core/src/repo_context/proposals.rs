//! Proposals for local context files (#2545, decisions in #2509).
//!
//! A repository may keep its agent context only in the working copy on this computer: a context
//! file git ignores ([`crate::inputs::ignored_context_files`]). The optimisation never puts such
//! a file into a pull request (that would publish what its people keep local). It leaves a
//! proposal in the state folder instead ([`DIR`]): the file, its content before and after, the
//! repository and the time. A person accepts it, which first keeps a backup with a time stamp in
//! the state folder ([`BACKUP_DIR`]) and writes the file only when it did not change since the
//! proposal, or discards it, which writes nothing.

use super::CONTEXT_FILES;
use super::plan::{Change, SourceFile};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The proposals, one JSON file each, in the state folder.
pub const DIR: &str = "context-proposals";
/// The backups accepting a proposal leaves, in the state folder.
pub const BACKUP_DIR: &str = "context-backups";

/// A proposed change of one local context file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    /// The proposal's id (its file name without `.json`).
    pub id: String,
    pub account: String,
    pub repo: String,
    /// The file's name at the top of the working copy (`CLAUDE.md`).
    pub file: String,
    /// The file on this computer.
    pub path: PathBuf,
    /// The content when the run read it; accepting writes only while the file still has it.
    pub before: String,
    pub after: String,
    /// When the proposal was made (RFC 3339).
    pub at: String,
    pub tokens_before: usize,
    pub tokens_after: usize,
    /// The checked changes of this file, for the before/after view.
    #[serde(default)]
    pub changes: Vec<Change>,
}

/// Why a proposal could not be accepted or discarded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposalError {
    /// No proposal has this id (accepted or discarded already, or replaced by a newer one).
    Missing(String),
    /// The file changed since the proposal (or is gone): the proposal is outdated and stays.
    Stale { file: String },
    /// A read or write failed.
    Io(String),
}

impl std::fmt::Display for ProposalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(id) => write!(f, "there is no context proposal {id}"),
            Self::Stale { file } => write!(
                f,
                "{file} changed since the proposal; the proposal is outdated, discard it"
            ),
            Self::Io(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for ProposalError {}

pub(super) fn io(path: &Path, e: &std::io::Error) -> ProposalError {
    ProposalError::Io(format!("{}: {e}", path.display()))
}

/// The local context files of the working copy `copy` the optimisation curates: the ones git
/// ignores, as plain files (a link or a reference file is left out, its source is curated, #2547),
/// with their content. A file that cannot be read as text is left out.
#[must_use]
pub fn local_files(copy: &Path) -> Vec<SourceFile> {
    crate::inputs::ignored_context_files(copy)
        .into_iter()
        .filter(|name| CONTEXT_FILES.contains(&name.as_str()))
        .filter_map(|name| {
            let path = copy.join(&name);
            let meta = std::fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || crate::inputs::context_reference(copy, &name).is_some() {
                return None;
            }
            let content = std::fs::read_to_string(&path).ok()?;
            Some(SourceFile {
                path: name,
                content: Some(content),
                sha: None,
            })
        })
        .collect()
}

fn dir(state_dir: &Path) -> PathBuf {
    state_dir.join(DIR)
}

/// A file name part of `text`: letters, digits, `-`, `_` and `.` stay, the rest becomes `_`.
pub(super) fn safe(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub(super) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The waiting proposals, oldest first. A broken file is left out.
///
/// # Errors
/// The folder cannot be read.
pub fn list(state_dir: &Path) -> Result<Vec<Proposal>, String> {
    let dir = dir(state_dir);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut found: Vec<Proposal> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
        .collect();
    found.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
    Ok(found)
}

/// The waiting proposals of `repo` of `account`, oldest first.
///
/// # Errors
/// The folder cannot be read.
pub fn for_repo(state_dir: &Path, account: &str, repo: &str) -> Result<Vec<Proposal>, String> {
    Ok(list(state_dir)?
        .into_iter()
        .filter(|p| p.belongs_to(account, repo))
        .collect())
}

impl Proposal {
    /// Whether the proposal is one of `repo` of `account` (the repository's name in any case).
    #[must_use]
    pub fn belongs_to(&self, account: &str, repo: &str) -> bool {
        self.account == account && self.repo.eq_ignore_ascii_case(repo)
    }
}

/// The waiting proposal `id`.
///
/// # Errors
/// There is no such proposal, or it cannot be read.
pub fn get(state_dir: &Path, id: &str) -> Result<Proposal, ProposalError> {
    if !valid_id(id) {
        return Err(ProposalError::Missing(id.to_owned()));
    }
    let path = dir(state_dir).join(format!("{id}.json"));
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| ProposalError::Io(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(ProposalError::Missing(id.to_owned()))
        }
        Err(e) => Err(io(&path, &e)),
    }
}

/// Stores a proposal made at `at` (`stamp` seconds); a waiting proposal for the same file of the
/// same repository is replaced, so a file has at most one. Returns the stored proposal.
///
/// # Errors
/// The folder or the file cannot be written.
pub fn propose(state_dir: &Path, mut proposal: Proposal, stamp: i64) -> Result<Proposal, String> {
    for old in list(state_dir)? {
        if old.belongs_to(&proposal.account, &proposal.repo) && old.file == proposal.file {
            let _ = std::fs::remove_file(dir(state_dir).join(format!("{}.json", old.id)));
        }
    }
    let dir = dir(state_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let base = format!("{stamp}-{}", safe(&proposal.file));
    let mut id = base.clone();
    let mut n = 1;
    while dir.join(format!("{id}.json")).exists() {
        n += 1;
        id = format!("{base}-{n}");
    }
    proposal.id = id;
    let path = dir.join(format!("{}.json", proposal.id));
    let json = serde_json::to_vec_pretty(&proposal).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(proposal)
}

/// Discards proposal `id` without writing the file.
///
/// # Errors
/// There is no such proposal, or it cannot be removed.
pub fn discard(state_dir: &Path, id: &str) -> Result<(), ProposalError> {
    get(state_dir, id)?;
    let path = dir(state_dir).join(format!("{id}.json"));
    std::fs::remove_file(&path).map_err(|e| io(&path, &e))
}

/// The backup's name for `file` at `now`: `<UTC time with milliseconds>-<file>`.
fn backup_name(file: &str, now: jiff::Timestamp) -> String {
    let utc = now.to_zoned(jiff::tz::TimeZone::UTC);
    format!(
        "{}{:03}Z-{}",
        utc.strftime("%Y%m%dT%H%M%S."),
        now.subsec_millisecond(),
        safe(file)
    )
}

/// Keeps `content` of `file` of `repo` of `account` as a backup taken at `now`
/// (`context-backups/<account>/<repo>/<time>-<file>`); its path.
pub(super) fn keep_backup(
    state_dir: &Path,
    (account, repo): (&str, &str),
    file: &str,
    content: &str,
    now: jiff::Timestamp,
) -> Result<PathBuf, ProposalError> {
    let folder = state_dir
        .join(BACKUP_DIR)
        .join(safe(account))
        .join(safe(repo));
    std::fs::create_dir_all(&folder).map_err(|e| io(&folder, &e))?;
    let name = backup_name(file, now);
    let mut backup = folder.join(&name);
    let mut n = 1;
    while backup.exists() {
        n += 1;
        backup = folder.join(format!("{name}.{n}"));
    }
    std::fs::write(&backup, content.as_bytes()).map_err(|e| io(&backup, &e))?;
    Ok(backup)
}

/// Accepts proposal `id` at `now`: keeps the file's current content as a backup in the state
/// folder (`context-backups/<account>/<repo>/<time>-<file>`), then writes the proposed content,
/// and removes the proposal. Returns the backup's path.
///
/// # Errors
/// There is no such proposal; the file changed since the proposal or is no plain file any more
/// ([`ProposalError::Stale`], nothing is written and the proposal stays); or a read or write
/// failed (the file is left as it was when the backup could not be written).
pub fn accept(state_dir: &Path, id: &str, now: jiff::Timestamp) -> Result<PathBuf, ProposalError> {
    let proposal = get(state_dir, id)?;
    let stale = || ProposalError::Stale {
        file: proposal.file.clone(),
    };
    let meta = std::fs::symlink_metadata(&proposal.path).map_err(|_| stale())?;
    if !meta.is_file() {
        return Err(stale());
    }
    let current = std::fs::read_to_string(&proposal.path).map_err(|_| stale())?;
    if current != proposal.before {
        return Err(stale());
    }
    let backup = keep_backup(
        state_dir,
        (&proposal.account, &proposal.repo),
        &proposal.file,
        &current,
        now,
    )?;
    let tmp = proposal
        .path
        .with_file_name(format!(".{}.gitoodo-tmp", proposal.file));
    std::fs::write(&tmp, proposal.after.as_bytes())
        .and_then(|()| {
            if let Ok(perm) = std::fs::metadata(&proposal.path).map(|m| m.permissions()) {
                let _ = std::fs::set_permissions(&tmp, perm);
            }
            std::fs::rename(&tmp, &proposal.path)
        })
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(&proposal.path, &e)
        })?;
    let file = dir(state_dir).join(format!("{id}.json"));
    std::fs::remove_file(&file).map_err(|e| io(&file, &e))?;
    Ok(backup)
}

#[cfg(test)]
mod tests;
