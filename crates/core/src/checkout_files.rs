//! Checkout files of a repository (`internal-notes`): git-ignored files every
//! worktree of the repository needs to build, test or deploy (`.env` files, signing configs,
//! `dart-defines.env`). The repository's list names, for each, a source on the main machine (a
//! file, or a folder whose files are all taken) and a target path relative to the repository
//! root.
//!
//! - [`discover`] offers the git-ignored files of the main machine's working copy that look like
//!   configuration or secrets; a symlink offers its real source. The person confirms each one
//!   (app or `gitoodo repo files`); nothing is taken silently.
//! - [`resolve`] finds the files of the list on the main machine, [`install`] copies them into a
//!   worktree (never a symlink, mode `0600`), adds their targets to the git exclude file and
//!   records them, so [`remove`] deletes them when the worktree is cleaned up. A worker machine gets
//!   them over the satellite connection with the local inputs (`crate::inputs::archive`).
//! - [`committed`] finds them in commits about to be pushed, so the push guard refuses those.
//!
//! Nothing here reads a file's content into a log, an error text or the brief: only paths.

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// Most entries of one repository's list.
pub const MAX_ENTRIES: usize = 32;
/// Most files one folder source gives.
pub const MAX_FOLDER_FILES: usize = 200;
/// Longest source or target path, in bytes.
pub const MAX_PATH: usize = 1024;
/// Most proposals [`discover`] offers at once.
pub const MAX_PROPOSALS: usize = 20;
/// Deepest folder level read below a folder source.
const MAX_DEPTH: usize = 8;
/// The record of the files [`install`] placed, in the worktree's own git folder.
const MANIFEST: &str = "gitoodo-checkout-files";
/// The line above the entries [`install`] adds to the exclude file.
const EXCLUDE_MARK: &str = "# Gitoodo checkout files: local copies, never commit them";
/// Words in a command name that says it only fetches local files (`checkout-secrets`).
const FETCH_WORDS: [&str; 6] = [
    "secret",
    "checkout",
    "dotenv",
    "credential",
    "env-file",
    "envfile",
];

/// What a wait for a missing command tells in the log (`dispatch.wait_escalated`): the way out
/// when the command only fetched git-ignored files.
pub const TOOL_WAIT_HINT: &str = "no machine has this command; if it only fetches git-ignored \
     files such as .env, set them up as checkout files (Settings → the repository → Workers → \
     Checkout files, or `gitoodo repo files`) and remove the tool: label";

/// One entry of a repository's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutFile {
    /// On the main machine: an absolute path or one below the home folder (`~/…`).
    pub source: String,
    /// Relative to the repository root (`/`-separated); empty is the root itself (a folder's
    /// files land there, a file keeps its name).
    #[serde(default)]
    pub target: String,
}

/// A file of the repository's working copy [`discover`] offers; confirmed, it becomes an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub source: String,
    pub target: String,
    /// The working copy holds a symlink there; `source` is where it leads.
    pub link: bool,
}

/// One file to place: `source` on the main machine, `dest` relative to the worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub source: PathBuf,
    pub dest: String,
    pub size: u64,
}

/// The list resolved on the main machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Provision {
    pub files: Vec<Placed>,
    /// Sources of the list that are not on the main machine (as the list names them).
    pub missing: Vec<String>,
}

impl Provision {
    /// The targets of the files, as the worktree has them.
    #[must_use]
    pub fn dests(&self) -> Vec<String> {
        self.files.iter().map(|f| f.dest.clone()).collect()
    }
}

fn plain_parts(path: &str) -> bool {
    Path::new(path)
        .components()
        .all(|c| !matches!(c, Component::ParentDir | Component::CurDir))
}

fn normalize_source(source: &str) -> Result<String, String> {
    let source = source.trim();
    let shown: String = source.chars().take(80).collect();
    if source.is_empty() {
        return Err("a checkout file needs a source on the main machine".into());
    }
    if source.len() > MAX_PATH || source.contains('\0') {
        return Err(format!("`{shown}` is no usable path"));
    }
    let windows_absolute = source.len() >= 3
        && source.as_bytes()[0].is_ascii_alphabetic()
        && source.as_bytes()[1] == b':'
        && matches!(source.as_bytes()[2], b'/' | b'\\');
    let absolute = source.starts_with('/') || source.starts_with("~/") || windows_absolute;
    if !absolute {
        return Err(format!(
            "`{shown}` must be a full path on the main machine (`/…` or `~/…`)"
        ));
    }
    let trimmed = source.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || trimmed == "~" || !plain_parts(trimmed) {
        return Err(format!("`{shown}` is no usable path"));
    }
    if trimmed
        .split(['/', '\\'])
        .any(|part| part.eq_ignore_ascii_case(".ssh"))
    {
        return Err(format!(
            "`{shown}` is in an SSH folder; SSH files never go to workers"
        ));
    }
    Ok(trimmed.to_owned())
}

fn normalize_target(target: &str) -> Result<String, String> {
    let mut target = target.trim();
    while let Some(rest) = target.strip_prefix("./") {
        target = rest;
    }
    let target = target.trim_end_matches('/');
    if target.is_empty() || target == "." {
        return Ok(String::new());
    }
    if target.len() > MAX_PATH || !crate::inputs::valid_dest(target) {
        let shown: String = target.chars().take(80).collect();
        return Err(format!(
            "`{shown}` must be a path inside the repository (relative, no `..`, not in `.git`)"
        ));
    }
    Ok(target.to_owned())
}

/// The list as it is stored: sources and targets cleaned, each entry once.
///
/// # Errors
/// A source that is no full path or lies in an SSH folder, a target outside the repository, or
/// more than [`MAX_ENTRIES`].
pub fn normalize(entries: &[CheckoutFile]) -> Result<Vec<CheckoutFile>, String> {
    let mut out: Vec<CheckoutFile> = Vec::new();
    for entry in entries {
        let clean = CheckoutFile {
            source: normalize_source(&entry.source)?,
            target: normalize_target(&entry.target)?,
        };
        if !out.contains(&clean) {
            out.push(clean);
        }
    }
    if out.len() > MAX_ENTRIES {
        return Err(format!("at most {MAX_ENTRIES} checkout files"));
    }
    Ok(out)
}

/// The source as a path on this machine (`~/…` below `home`).
#[must_use]
pub fn expand(source: &str, home: &Path) -> PathBuf {
    source
        .strip_prefix("~/")
        .map_or_else(|| PathBuf::from(source), |rest| home.join(rest))
}

/// `path` as people read it: `~/…` below `home`, else as it is.
#[must_use]
pub fn shown(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).map_or_else(
        |_| path.display().to_string(),
        |rel| {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            format!("~/{}", parts.join("/"))
        },
    )
}

fn joined(target: &str, rel: &str) -> String {
    if target.is_empty() {
        rel.to_owned()
    } else {
        format!("{target}/{rel}")
    }
}

/// The files below `dir` (relative, `/`-separated) with their sizes: plain files and symlinks to
/// files; no `.git`, no symlinked folder, at most [`MAX_FOLDER_FILES`].
fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf, u64)>) {
    if depth > MAX_DEPTH || out.len() >= MAX_FOLDER_FILES {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if out.len() >= MAX_FOLDER_FILES {
            return;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case(".ssh") {
            continue;
        }
        let Ok(link) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if link.is_dir() {
            walk(root, &path, depth + 1, out);
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        out.push((rel.join("/"), path, meta.len()));
    }
}

/// The list `entries` on this machine (the main machine): every file to place and the sources
/// that are missing. The first entry that gives a target wins. Reads no content.
#[must_use]
pub fn resolve(entries: &[CheckoutFile], home: &Path) -> Provision {
    let mut out = Provision::default();
    let add = |out: &mut Provision, source: PathBuf, dest: String, size: u64| {
        if crate::inputs::valid_dest(&dest) && !out.files.iter().any(|f| f.dest == dest) {
            out.files.push(Placed { source, dest, size });
        }
    };
    for entry in entries {
        let path = expand(&entry.source, home);
        let Ok(meta) = std::fs::metadata(&path) else {
            out.missing.push(entry.source.clone());
            continue;
        };
        if meta.is_file() {
            let dest = if entry.target.is_empty() {
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            } else {
                entry.target.clone()
            };
            add(&mut out, path, dest, meta.len());
        } else if meta.is_dir() {
            let mut files = Vec::new();
            walk(&path, &path, 0, &mut files);
            for (rel, file, size) in files {
                add(&mut out, file, joined(&entry.target, &rel), size);
            }
        } else {
            out.missing.push(entry.source.clone());
        }
    }
    out
}

/// The worktree's own git folder: `.git` itself, or where its `.git` file points.
#[must_use]
pub fn git_dir(worktree: &Path) -> Option<PathBuf> {
    let dot = worktree.join(".git");
    let meta = std::fs::symlink_metadata(&dot).ok()?;
    if meta.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let to = text.trim().strip_prefix("gitdir:")?.trim();
    let to = Path::new(to);
    Some(if to.is_absolute() {
        to.to_path_buf()
    } else {
        worktree.join(to)
    })
}

/// The git folder shared by all worktrees of the clone `git_dir` belongs to.
fn common_dir(git_dir: &Path) -> PathBuf {
    std::fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .map_or_else(
            || git_dir.to_path_buf(),
            |text| {
                let to = Path::new(&text);
                if to.is_absolute() {
                    to.to_path_buf()
                } else {
                    git_dir.join(to)
                }
            },
        )
}

/// The exclude file git reads for the worktree (`info/exclude` of the shared git folder).
#[must_use]
pub fn exclude_file(worktree: &Path) -> Option<PathBuf> {
    git_dir(worktree).map(|dir| common_dir(&dir).join("info").join("exclude"))
}

/// Adds `/<dest>` for each of `dests` to the worktree's exclude file, once.
///
/// # Errors
/// The exclude file cannot be read or written, or the worktree has no git folder.
pub fn exclude(worktree: &Path, dests: &[String]) -> std::io::Result<()> {
    use std::io::Write as _;
    if dests.is_empty() {
        return Ok(());
    }
    let file = exclude_file(worktree)
        .ok_or_else(|| std::io::Error::other("the worktree has no git folder"))?;
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let present: std::collections::BTreeSet<&str> = text.lines().map(str::trim).collect();
    let lines: Vec<String> = dests
        .iter()
        .map(|dest| format!("/{dest}"))
        .filter(|line| !present.contains(line.as_str()))
        .collect();
    if lines.is_empty() {
        return Ok(());
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)?;
    let mut add = String::new();
    if !text.is_empty() && !text.ends_with('\n') {
        add.push('\n');
    }
    if !present.contains(EXCLUDE_MARK) {
        add.push_str(EXCLUDE_MARK);
        add.push('\n');
    }
    for line in lines {
        add.push_str(&line);
        add.push('\n');
    }
    out.write_all(add.as_bytes())
}

/// The targets [`install`] placed in the worktree and has not removed yet.
#[must_use]
pub fn recorded(worktree: &Path) -> Vec<String> {
    git_dir(worktree)
        .and_then(|dir| std::fs::read_to_string(dir.join(MANIFEST)).ok())
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| crate::inputs::valid_dest(line))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn record(worktree: &Path, dests: &[String]) -> std::io::Result<()> {
    let Some(dir) = git_dir(worktree) else {
        return Err(std::io::Error::other("the worktree has no git folder"));
    };
    let mut all = recorded(worktree);
    for dest in dests {
        if !all.contains(dest) {
            all.push(dest.clone());
        }
    }
    let mut text = all.join("\n");
    text.push('\n');
    std::fs::write(dir.join(MANIFEST), text)
}

/// Which of `dests` git tracks in `worktree` (a checkout file never replaces one of them).
fn tracked(worktree: &Path, dests: &[String]) -> std::collections::BTreeSet<String> {
    if dests.is_empty() {
        return std::collections::BTreeSet::new();
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(worktree)
        .args(["ls-files", "-z", "--"])
        .args(dests)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    out.ok()
        .filter(|o| o.status.success())
        .map(|o| {
            o.stdout
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Writes `from` to `to` readable for the user only (`0600`), through a temporary file beside it.
fn write_private(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = to
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = to.with_file_name(format!(".{name}.gitoodo-tmp"));
    let _ = std::fs::remove_file(&tmp);
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = options.open(&tmp)?;
        let mut input = std::fs::File::open(from)?;
        std::io::copy(&mut input, &mut out)?;
        out.sync_all()?;
        drop(out);
        if std::fs::symlink_metadata(to).is_ok_and(|m| m.file_type().is_symlink()) {
            std::fs::remove_file(to)?;
        }
        std::fs::rename(&tmp, to)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Whether `to` is a plain file with the bytes of `from` and the user's mode only.
fn current(from: &Path, to: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(to) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if meta.permissions().mode() & 0o077 != 0 {
            return false;
        }
    }
    match (std::fs::read(from), std::fs::read(to)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Places `files` (`source` on this machine, `dest` relative to `worktree`): a copy, never a
/// symlink, readable for the user only (`0600`); a changed source replaces the older copy. A
/// target git tracks is left alone. Every target goes into the exclude file and the worktree's
/// record ([`recorded`]). Returns how many files were written.
///
/// # Errors
/// A file that cannot be read or written; the error names paths only.
pub fn install(worktree: &Path, files: &[(PathBuf, String)]) -> std::io::Result<usize> {
    let dests: Vec<String> = files
        .iter()
        .map(|(_, dest)| dest.clone())
        .filter(|dest| crate::inputs::valid_dest(dest))
        .collect();
    if dests.is_empty() {
        return Ok(0);
    }
    let tracked = tracked(worktree, &dests);
    let mut placed = Vec::new();
    let mut written = 0;
    for (from, dest) in files {
        if !crate::inputs::valid_dest(dest) || tracked.contains(dest) {
            continue;
        }
        let to = worktree.join(dest);
        if !current(from, &to) {
            write_private(from, &to).map_err(|e| {
                std::io::Error::new(e.kind(), format!("checkout file `{dest}`: {e}"))
            })?;
            written += 1;
        }
        placed.push(dest.clone());
    }
    // The same record whatever order the files came in (a satellite reads them from a folder).
    placed.sort();
    placed.dedup();
    exclude(worktree, &placed)?;
    record(worktree, &placed)?;
    Ok(written)
}

/// Resolves `entries` and places them in `worktree` ([`resolve`], [`install`]).
///
/// # Errors
/// As [`install`].
pub fn provide(
    entries: &[CheckoutFile],
    home: &Path,
    worktree: &Path,
) -> std::io::Result<Provision> {
    let provision = resolve(entries, home);
    let files: Vec<(PathBuf, String)> = provision
        .files
        .iter()
        .map(|f| (f.source.clone(), f.dest.clone()))
        .collect();
    install(worktree, &files)?;
    Ok(provision)
}

/// [`provide`] for a worktree Gitoodo opens for a person (an agent session): a failure or a
/// missing source is logged with paths only, the session opens anyway.
pub fn provide_logged(entries: &[CheckoutFile], home: &Path, worktree: &Path) {
    if entries.is_empty() {
        return;
    }
    match provide(entries, home, worktree) {
        Ok(provision) => {
            tracing::info!(
                event = "session.checkout_files_placed",
                files = provision.files.len(),
                "checkout files placed in the worktree"
            );
            if !provision.missing.is_empty() {
                tracing::warn!(event = "session.checkout_file_missing", files = %provision.missing.join(","), "the source of a checkout file is missing on this computer");
            }
        }
        Err(error) => {
            tracing::warn!(event = "session.checkout_files_failed", error = %error, "checkout files not placed in the worktree");
        }
    }
}

/// Deletes the checkout files [`install`] placed in `worktree` (at its cleanup) and their record.
/// Returns how many were deleted.
pub fn remove(worktree: &Path) -> usize {
    let mut removed = 0;
    for dest in recorded(worktree) {
        let path = worktree.join(&dest);
        if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_dir())
            && std::fs::remove_file(&path).is_ok()
        {
            removed += 1;
        }
    }
    if let Some(dir) = git_dir(worktree) {
        let _ = std::fs::remove_file(dir.join(MANIFEST));
    }
    removed
}

/// Most names the brief lists.
const BRIEF_NAMES: usize = 8;

/// The brief's sentence on the checkout files in place; empty without any.
#[must_use]
pub fn brief_line(dests: &[String], missing: &[String]) -> String {
    let names = |list: &[String]| {
        let mut text = list
            .iter()
            .take(BRIEF_NAMES)
            .map(|d| format!("`{d}`"))
            .collect::<Vec<_>>()
            .join(", ");
        if list.len() > BRIEF_NAMES {
            text.push_str(&format!(" and {} more", list.len() - BRIEF_NAMES));
        }
        text
    };
    let mut out = String::new();
    if !dests.is_empty() {
        out.push_str(&format!(
            "Checkout files: Gitoodo placed {} in your worktree (git-ignored copies, never commit \
             them); setup steps that only fetch them, such as a secrets script the docs name, are \
             done.",
            names(dests)
        ));
    }
    if !missing.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!(
            "Missing on the main machine: {}; if the work cannot be done without them, run \
             `gitoodo worker needs --data PATH --reason \"why\"` and stop.",
            names(missing)
        ));
    }
    out
}

/// Whether a worker's hand-back for the commands `tools` with `reason` is about files the
/// repository's checkout files (`dests`) provide: the reason names one of them, or a command's
/// name says it only fetches local files (`checkout-secrets`). Never without checkout files.
#[must_use]
pub fn covers(tools: &[String], reason: &str, dests: &[String]) -> bool {
    if dests.is_empty() {
        return false;
    }
    let reason = reason.to_lowercase();
    let named = dests.iter().any(|dest| {
        let name = dest.rsplit('/').next().unwrap_or(dest).to_lowercase();
        name.len() >= 3 && (reason.contains(&name) || reason.contains(&dest.to_lowercase()))
    });
    named || tools.iter().any(|tool| fetch_only(tool))
}

/// Whether the command name says it only fetches local files (`checkout-secrets`).
#[must_use]
pub fn fetch_only(tool: &str) -> bool {
    let tool = tool.to_lowercase();
    FETCH_WORDS.iter().any(|word| tool.contains(word))
}

/// Of `guarded` (checkout targets; a folder guards everything below it), the paths the commits
/// `base...head` in the repository `dir` add or change, so a push of them is refused. `None` when
/// git cannot compare (a missing base).
#[must_use]
pub fn committed(dir: &Path, base: &str, head: &str, guarded: &[String]) -> Option<Vec<String>> {
    if guarded.is_empty() {
        return Some(Vec::new());
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--diff-filter=ACM",
            &format!("{base}...{head}"),
            "--",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let changed: Vec<String> = out
        .stdout
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    Some(
        changed
            .into_iter()
            .filter(|path| {
                guarded
                    .iter()
                    .any(|g| path == g || (!g.is_empty() && path.starts_with(&format!("{g}/"))))
            })
            .collect(),
    )
}

/// What [`committed`] guards in the worktree or copy `dir`: the targets of `entries` resolved on
/// this machine and the files placed in `dir` ([`recorded`]).
#[must_use]
pub fn guarded(entries: &[CheckoutFile], home: &Path, dir: &Path) -> Vec<String> {
    let mut out = resolve(entries, home).dests();
    for dest in recorded(dir) {
        if !out.contains(&dest) {
            out.push(dest);
        }
    }
    // A folder entry guards its target folder, also for files it gets later.
    for entry in entries {
        let target = entry.target.trim_end_matches('/');
        if !target.is_empty()
            && std::fs::metadata(expand(&entry.source, home)).is_ok_and(|m| m.is_dir())
            && !out.iter().any(|d| d == target)
        {
            out.push(target.to_owned());
        }
    }
    out
}

/// What a worker hears when it hands its issue back for a command that only fetches the
/// checkout files `dests`, which are in its worktree already.
#[must_use]
pub fn in_place_answer(dests: &[String]) -> String {
    let list = dests
        .iter()
        .take(BRIEF_NAMES)
        .map(|d| format!("`{d}`"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "the repository's checkout files {list} are already in your worktree (Gitoodo placed \
         them; git-ignored, never commit them). A step that only fetches them, such as a secrets \
         script the docs name, is done: go on without the command"
    )
}

/// Of the commands `tools` an issue waits for, those whose `tool:` label goes once the
/// repository has checkout files `dests`: the commands named like a fetch of such files
/// ([`fetch_only`]). None without checkout files.
#[must_use]
pub fn relieved_tools(tools: &[String], dests: &[String]) -> Vec<String> {
    if dests.is_empty() {
        return Vec::new();
    }
    tools.iter().filter(|t| fetch_only(t)).cloned().collect()
}

/// The comment on an issue whose `tool:` labels `labels` Gitoodo removed because the
/// repository's checkout files take their place, in the issue's forge language.
#[must_use]
pub fn relief_comment(locale: crate::forge_language::Locale, labels: &[String]) -> String {
    use crate::forge_language::Locale;
    let list = labels
        .iter()
        .map(|l| format!("`{l}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let text = match locale {
        // spellchecker:off (German and Spanish text)
        Locale::De => format!(
            "Gitoodo hat {list} entfernt: Kein Rechner hat diesen Befehl, und er holt nur \
             Dateien, die dieses Repository jetzt als Checkout-Dateien in jeden Worktree legt. \
             Das Issue startet wieder, mit den Dateien an Ort und Stelle. Braucht es den Befehl \
             wirklich, setze das Label wieder; ein zweites Mal entfernt Gitoodo es nicht."
        ),
        Locale::Es => format!(
            "Gitoodo quitó {list}: ninguna máquina tiene ese comando y solo obtiene archivos que \
             este repositorio ahora coloca en cada worktree como archivos de checkout. La \
             incidencia vuelve a empezar con los archivos en su sitio. Si de verdad necesita el \
             comando, vuelve a poner la etiqueta; Gitoodo no la quitará una segunda vez."
        ),
        // spellchecker:on
        Locale::Ar => format!(
            "أزال Gitoodo {list}: لا يملك أي جهاز هذا الأمر، وهو يجلب فقط ملفات يضعها هذا \
             المستودع الآن في كل شجرة عمل كملفات checkout. تبدأ المسألة من جديد والملفات في \
             مكانها. إن كانت تحتاج الأمر فعلًا، فأعد وضع التسمية؛ لن يزيلها Gitoodo مرة ثانية."
        ),
        Locale::Hi => format!(
            "Gitoodo ने {list} हटा दिया: किसी मशीन में यह कमांड नहीं है, और यह सिर्फ़ वे फ़ाइलें \
             लाती है जिन्हें यह रिपॉज़िटरी अब चेकआउट फ़ाइलों के रूप में हर वर्कट्री में रखती है। \
             इश्यू फ़ाइलों के साथ फिर से शुरू होता है। अगर इसे सच में वह कमांड चाहिए, तो लेबल फिर \
             से लगाएँ; Gitoodo इसे दूसरी बार नहीं हटाएगा।"
        ),
        Locale::ZhHans => format!(
            "Gitoodo 移除了 {list}：没有任何机器拥有该命令，而它只是获取本仓库现在作为检出文件\
             放入每个工作树的文件。该议题将带着这些文件重新开始。如果确实需要该命令，请重新加上\
             该标签；Gitoodo 不会再次移除它。"
        ),
        Locale::En => format!(
            "Gitoodo removed {list}: no machine has that command, and it only fetches files this \
             repository now places in every worktree as checkout files. The issue starts again \
             with the files in place. If it really needs the command, put the label back; \
             Gitoodo will not remove it a second time."
        ),
    };
    format!("{text}\n\n<!-- gitoodo:auto -->")
}

/// The worker-facing refusal of a delivery whose commits hold the checkout files `paths`.
#[must_use]
pub fn refusal(paths: &[String]) -> String {
    let list = paths
        .iter()
        .map(|p| format!("`{p}`"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "refused: the commits add the checkout file(s) {list}. They are local copies of \
         git-ignored files and are never committed: remove them from the commits (`git rm \
         --cached PATH`, then amend or rewrite the commit that added them), keep the files in \
         the worktree, and deliver again"
    )
}

/// Endings of a template a repository tracks for a local file; never offered themselves.
const TEMPLATE_SUFFIXES: [&str; 4] = [".example", ".sample", ".template", ".dist"];
/// Endings of key stores, certificates and keys.
const KEY_ENDINGS: [&str; 9] = [
    ".keystore",
    ".jks",
    ".p12",
    ".pfx",
    ".p8",
    ".pem",
    ".key",
    ".mobileprovision",
    ".secrets",
];
/// Whole names of well-known local configuration files.
const NAMES: [&str; 10] = [
    "key.properties",
    "googleservice-info.plist",
    "google-services.json",
    ".dev.vars",
    "secrets.json",
    "secrets.yaml",
    "secrets.yml",
    "credentials.json",
    "service-account.json",
    ".envrc",
];

/// Whether a file named `name` looks like local configuration or a secret a checkout needs.
#[must_use]
pub fn looks_like_checkout(name: &str) -> bool {
    let lower = name.to_lowercase();
    if TEMPLATE_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
        return false;
    }
    lower == ".env"
        || lower.starts_with(".env.")
        || lower.ends_with(".env")
        || (lower.starts_with("dart-defines")
            && (lower.ends_with(".json") || lower.ends_with(".env")))
        || KEY_ENDINGS.iter().any(|e| lower.ends_with(e))
        || NAMES.contains(&lower.as_str())
}

/// The files git ignores in the working copy `copy` (ignored folders as one entry ending in `/`).
fn ignored_files(copy: &Path) -> Vec<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(copy)
        .args([
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "--no-empty-directory",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    out.ok()
        .filter(|o| o.status.success())
        .map(|o| {
            o.stdout
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Whether the configured `entries` give the target `rel` or the file `real` already.
fn configured(entries: &[CheckoutFile], home: &Path, rel: &str, real: &Path) -> bool {
    entries.iter().any(|e| {
        let source = expand(&e.source, home);
        let source = source.canonicalize().unwrap_or(source);
        e.target == rel || source == real || real.starts_with(&source)
    })
}

/// The git-ignored files of the working copy `copy` that look like configuration or secrets
/// ([`looks_like_checkout`]) and are not in `entries` yet, at most [`MAX_PROPOSALS`]. A symlink
/// offers the file it leads to as the source; a dangling one, a folder and anything in an SSH
/// folder are left out. Reads names and metadata only, never content.
#[must_use]
pub fn discover(copy: &Path, home: &Path, entries: &[CheckoutFile]) -> Vec<Proposal> {
    let mut out = Vec::new();
    let canonical_home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut ignored = ignored_files(copy);
    ignored.sort();
    for rel in ignored {
        if out.len() >= MAX_PROPOSALS {
            break;
        }
        if rel.ends_with('/') || !crate::inputs::valid_dest(&rel) {
            continue;
        }
        let name = rel.rsplit('/').next().unwrap_or(&rel);
        if !looks_like_checkout(name) || rel.split('/').any(|p| p.eq_ignore_ascii_case(".ssh")) {
            continue;
        }
        let path = copy.join(&rel);
        let Ok(link) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let Ok(real) = path.canonicalize() else {
            continue;
        };
        if !std::fs::metadata(&real).is_ok_and(|m| m.is_file())
            || real.components().any(|c| c.as_os_str() == ".ssh")
            || configured(entries, home, &rel, &real)
        {
            continue;
        }
        let is_link = link.file_type().is_symlink();
        let source = match shown(&real, &canonical_home) {
            under_home if under_home.starts_with("~/") => under_home,
            _ if is_link => real.display().to_string(),
            _ => shown(&path, home),
        };
        out.push(Proposal {
            source,
            target: rel,
            link: is_link,
        });
    }
    out
}

/// What the settings show next to a repository's list: proposals from its working copy and the
/// sources that are missing on this machine. Paths only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Survey {
    pub proposals: Vec<Proposal>,
    pub missing: Vec<String>,
    /// The working copy exists on this machine (without it there is nothing to propose).
    pub copy: bool,
}

/// [`Survey`] of `entries` with the working copy `copy` ([`discover`], [`resolve`]).
#[must_use]
pub fn survey(copy: &Path, home: &Path, entries: &[CheckoutFile]) -> Survey {
    let present = copy.is_dir();
    Survey {
        proposals: if present {
            discover(copy, home, entries)
        } else {
            Vec::new()
        },
        missing: resolve(entries, home).missing,
        copy: present,
    }
}

#[cfg(test)]
mod tests;
