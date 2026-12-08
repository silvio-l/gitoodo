//! Merging duplicate local context files (#2547, decisions in #2509).
//!
//! Two context files a repository keeps only on this computer (git ignores them) with mostly the
//! same content (`CLAUDE.md` and `AGENTS.md`) drift apart: one gets curated, the other goes stale.
//! The optimisation proposes to merge them ([`propose`]): the file changed last is the source, the
//! others become a reference to it, a symlink on macOS and Linux and a short reference file
//! (`@CLAUDE.md`, [`crate::inputs::reference_text`]) on Windows ([`Reference::native`]). A person
//! sees which file is the source, may pick another one and accepts ([`accept`]), which first keeps
//! a backup of every file in the state folder, or discards the proposal ([`discard`]); a discarded
//! pair is not proposed again. Workers get the source's content under every name
//! ([`crate::inputs::ignored_context_files`]).

use super::proposals::{ProposalError, io, keep_backup, safe, valid_id};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The merge proposals, one JSON file each, in the state folder.
pub const DIR: &str = "context-merges";
/// The pairs a person kept apart, below [`DIR`].
const DECLINED: &str = "declined";
/// The files that stand for each other: each agent reads one of them. `CLAUDE.local.md` adds to
/// `CLAUDE.md` on purpose and is never merged.
const MERGED: &[&str] = &["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
/// Share of the smaller file's lines the other one has too, in percent, from which two files are
/// duplicates.
pub const SIMILAR: u8 = 60;
/// Fewest lines with words the smaller file needs: two short files are no duplicates by chance.
const MIN_LINES: usize = 3;

/// How a reference is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    /// A symlink to the source in the same folder (macOS, Linux).
    Link,
    /// A short file naming the source (`@CLAUDE.md`), where no symlink can be made (Windows).
    File,
}

impl Reference {
    /// The reference of this system.
    #[must_use]
    pub fn native() -> Self {
        if cfg!(unix) { Self::Link } else { Self::File }
    }
}

/// One of the files of a merge proposal as it was when proposed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeFile {
    /// The file's name at the top of the working copy (`CLAUDE.md`).
    pub name: String,
    /// The content when proposed; accepting writes only while the file still has it.
    pub content: String,
    /// When the file was changed last (RFC 3339), when the system tells.
    pub modified: Option<String>,
    pub tokens: usize,
}

/// A proposal to merge duplicate local context files into one source and references to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merge {
    /// The proposal's id (its file name without `.json`).
    pub id: String,
    pub account: String,
    pub repo: String,
    /// The working copy on this computer the files are in.
    pub folder: PathBuf,
    /// The files, the proposed source first.
    pub files: Vec<MergeFile>,
    /// The proposed source: the file changed last.
    pub source: String,
    /// How much of the smaller file the other has too, in percent (the least of the pairs).
    pub similarity: u8,
    /// When the proposal was made (RFC 3339).
    pub at: String,
}

impl Merge {
    /// Whether the proposal is one of `repo` of `account` (the repository's name in any case).
    #[must_use]
    pub fn belongs_to(&self, account: &str, repo: &str) -> bool {
        self.account == account && self.repo.eq_ignore_ascii_case(repo)
    }

    /// The names of the files, sorted: what a person kept apart is known by them.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.files.iter().map(|f| f.name.clone()).collect();
        names.sort();
        names
    }
}

/// The lines of `text` that carry words, trimmed, counted.
fn lines(text: &str) -> HashMap<&str, usize> {
    let mut out = HashMap::new();
    for line in text.lines().map(str::trim) {
        if line.chars().filter(|c| c.is_alphanumeric()).count() >= 3 {
            *out.entry(line).or_insert(0) += 1;
        }
    }
    out
}

/// How much of the smaller of `a` and `b` the other has too, in percent: the share of its lines
/// with words found in the other one. `0` when the smaller has fewer than [`MIN_LINES`].
#[must_use]
pub fn similarity(a: &str, b: &str) -> u8 {
    let (a, b) = (lines(a), lines(b));
    let size = |l: &HashMap<&str, usize>| l.values().sum::<usize>();
    let smaller = size(&a).min(size(&b));
    if smaller < MIN_LINES {
        return 0;
    }
    let common: usize = a
        .iter()
        .map(|(line, n)| (*n).min(b.get(line).copied().unwrap_or(0)))
        .sum();
    u8::try_from(common * 100 / smaller).unwrap_or(100)
}

/// A local context file a merge may take: ignored by git, plain, no reference, with text.
struct Found {
    name: String,
    content: String,
    modified: Option<std::time::SystemTime>,
}

/// The duplicate local context files of the working copy `copy`: the source (changed last) first,
/// then the files that share at least [`SIMILAR`] percent with it, and the least similarity.
/// `None` when no two are duplicates.
#[must_use]
pub fn duplicates(copy: &Path) -> Option<(Vec<MergeFile>, u8)> {
    let mut found: Vec<Found> = crate::inputs::ignored_context_files(copy)
        .into_iter()
        .filter(|name| MERGED.contains(&name.as_str()))
        .filter_map(|name| {
            let path = copy.join(&name);
            let meta = std::fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || crate::inputs::context_reference(copy, &name).is_some() {
                return None;
            }
            let content = std::fs::read_to_string(&path).ok()?;
            Some(Found {
                name,
                content,
                modified: meta.modified().ok(),
            })
        })
        .collect();
    // Changed last first; the same time keeps the order of the names.
    found.sort_by_key(|f| std::cmp::Reverse(f.modified));
    for (i, source) in found.iter().enumerate() {
        let mut least = 100;
        let alike: Vec<&Found> = found
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .filter_map(|(_, other)| {
                let similar = similarity(&source.content, &other.content);
                (similar >= SIMILAR).then(|| {
                    least = least.min(similar);
                    other
                })
            })
            .collect();
        if alike.is_empty() {
            continue;
        }
        let file = |f: &Found| MergeFile {
            name: f.name.clone(),
            content: f.content.clone(),
            modified: f
                .modified
                .and_then(|m| jiff::Timestamp::try_from(m).ok())
                .map(|t| t.to_string()),
            tokens: super::plan::tokens_of(&f.content),
        };
        let files = std::iter::once(source)
            .chain(alike)
            .map(file)
            .collect::<Vec<_>>();
        return Some((files, least));
    }
    None
}

fn dir(state_dir: &Path) -> PathBuf {
    state_dir.join(DIR)
}

fn declined_file(state_dir: &Path, account: &str, repo: &str) -> PathBuf {
    dir(state_dir)
        .join(DECLINED)
        .join(format!("{}__{}.json", safe(account), safe(repo)))
}

/// The sets of files of `repo` a person kept apart.
fn declined(state_dir: &Path, account: &str, repo: &str) -> Vec<Vec<String>> {
    std::fs::read(declined_file(state_dir, account, repo))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The waiting merge proposals, oldest first. A broken file is left out.
///
/// # Errors
/// The folder cannot be read.
pub fn list(state_dir: &Path) -> Result<Vec<Merge>, String> {
    let dir = dir(state_dir);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut found: Vec<Merge> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
        .collect();
    found.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
    Ok(found)
}

/// The waiting merge proposals of `repo` of `account`.
///
/// # Errors
/// The folder cannot be read.
pub fn for_repo(state_dir: &Path, account: &str, repo: &str) -> Result<Vec<Merge>, String> {
    Ok(list(state_dir)?
        .into_iter()
        .filter(|m| m.belongs_to(account, repo))
        .collect())
}

/// The waiting merge proposal `id`.
///
/// # Errors
/// There is no such proposal, or it cannot be read.
pub fn get(state_dir: &Path, id: &str) -> Result<Merge, ProposalError> {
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

/// Looks for duplicate context files in the working copy `copy` of `repo` of `account` at `now`
/// and keeps the repository's merge proposal up to date: a new one when files are duplicates a
/// person did not keep apart, the waiting one while its files are unchanged, none when there are
/// no duplicates any more. The waiting proposal afterwards.
///
/// # Errors
/// The state folder cannot be read or written.
pub fn propose(
    state_dir: &Path,
    (account, repo): (&str, &str),
    copy: &Path,
    now: jiff::Timestamp,
) -> Result<Option<Merge>, String> {
    let waiting = for_repo(state_dir, account, repo)?;
    let remove = |merge: &Merge| {
        let _ = std::fs::remove_file(dir(state_dir).join(format!("{}.json", merge.id)));
    };
    let Some((files, similarity)) = duplicates(copy) else {
        waiting.iter().for_each(remove);
        return Ok(None);
    };
    let source = files[0].name.clone();
    let merge = Merge {
        id: format!("{}-{}", now.as_second(), safe(repo)),
        account: account.to_owned(),
        repo: repo.to_owned(),
        folder: copy.to_path_buf(),
        files,
        source,
        similarity,
        at: now.to_string(),
    };
    if declined(state_dir, account, repo).contains(&merge.names()) {
        waiting.iter().for_each(remove);
        return Ok(None);
    }
    let same = |old: &Merge| {
        old.folder == merge.folder
            && old.files.len() == merge.files.len()
            && old.files.iter().all(|f| {
                merge
                    .files
                    .iter()
                    .any(|n| n.name == f.name && n.content == f.content)
            })
    };
    if let Some(old) = waiting.iter().find(|old| same(old)) {
        waiting.iter().filter(|w| w.id != old.id).for_each(remove);
        return Ok(Some(old.clone()));
    }
    waiting.iter().for_each(remove);
    let mut merge = merge;
    let base = merge.id.clone();
    let mut n = 1;
    while dir(state_dir).join(format!("{}.json", merge.id)).exists() {
        n += 1;
        merge.id = format!("{base}-{n}");
    }
    write_json(&dir(state_dir).join(format!("{}.json", merge.id)), &merge)?;
    Ok(Some(merge))
}

/// Discards merge proposal `id`: nothing is written and its files are not proposed again.
///
/// # Errors
/// There is no such proposal, or it cannot be removed.
pub fn discard(state_dir: &Path, id: &str) -> Result<(), ProposalError> {
    let merge = get(state_dir, id)?;
    let mut kept = declined(state_dir, &merge.account, &merge.repo);
    let names = merge.names();
    if !kept.contains(&names) {
        kept.push(names);
        write_json(
            &declined_file(state_dir, &merge.account, &merge.repo),
            &kept,
        )
        .map_err(ProposalError::Io)?;
    }
    let path = dir(state_dir).join(format!("{id}.json"));
    std::fs::remove_file(&path).map_err(|e| io(&path, &e))
}

/// Replaces the file at `path` with a reference to `source` of the same folder.
fn make_reference(path: &Path, source: &str, how: Reference) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.gitoodo-tmp"));
    let _ = std::fs::remove_file(&tmp);
    let made = match how {
        #[cfg(unix)]
        Reference::Link => std::os::unix::fs::symlink(source, &tmp),
        #[cfg(not(unix))]
        Reference::Link => std::fs::write(&tmp, crate::inputs::reference_text(source)),
        Reference::File => std::fs::write(&tmp, crate::inputs::reference_text(source)),
    };
    made.and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

/// Accepts merge proposal `id` with `source` as the source at `now`: keeps every file's content
/// as a backup in the state folder (`context-backups/<account>/<repo>/`), leaves the source as it
/// is and turns every other file into a reference to it (`how`), then removes the proposal.
/// Returns the backups, the source's first.
///
/// # Errors
/// There is no such proposal or `source` is none of its files ([`ProposalError::Missing`]); a
/// file changed since the proposal or is no plain file any more ([`ProposalError::Stale`],
/// nothing is written and the proposal stays); or a read or write failed.
pub fn accept(
    state_dir: &Path,
    id: &str,
    source: &str,
    now: jiff::Timestamp,
    how: Reference,
) -> Result<Vec<PathBuf>, ProposalError> {
    let merge = get(state_dir, id)?;
    if !merge.files.iter().any(|f| f.name == source) {
        return Err(ProposalError::Missing(format!("{id}: {source}")));
    }
    for file in &merge.files {
        let path = merge.folder.join(&file.name);
        let stale = || ProposalError::Stale {
            file: file.name.clone(),
        };
        let plain = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
        let current = std::fs::read_to_string(&path).map_err(|_| stale())?;
        if !plain || current != file.content {
            return Err(stale());
        }
    }
    let mut ordered: Vec<&MergeFile> = merge.files.iter().collect();
    ordered.sort_by_key(|f| f.name != source);
    let mut backups = Vec::with_capacity(ordered.len());
    for file in &ordered {
        backups.push(keep_backup(
            state_dir,
            (&merge.account, &merge.repo),
            &file.name,
            &file.content,
            now,
        )?);
    }
    for file in ordered.iter().filter(|f| f.name != source) {
        let path = merge.folder.join(&file.name);
        make_reference(&path, source, how).map_err(|e| io(&path, &e))?;
    }
    let path = dir(state_dir).join(format!("{id}.json"));
    std::fs::remove_file(&path).map_err(|e| io(&path, &e))?;
    Ok(backups)
}

#[cfg(test)]
mod tests;
