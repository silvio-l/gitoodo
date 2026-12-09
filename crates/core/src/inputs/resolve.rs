//! Looks named inputs up on the main host (blocking: reads files and runs git).

use super::{FOLDER, Item, Kind, MAX_FILES, Named, Resolved};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Deepest folder level read below a named folder.
const MAX_DEPTH: usize = 32;

/// The transcript of agent session `id` in the agents' session folders of `home`: Claude Code
/// keeps `projects/<folder>/<id>.jsonl` (below `CLAUDE_CONFIG_DIR` when set), Codex
/// `sessions/<year>/<month>/<day>/rollout-…-<id>.jsonl` (below `CODEX_HOME`).
#[must_use]
pub fn session_file(
    home: &Path,
    id: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let claude = env("CLAUDE_CONFIG_DIR")
        .filter(|d| !d.is_empty())
        .map_or_else(|| home.join(".claude"), PathBuf::from);
    let name = format!("{id}.jsonl");
    if let Ok(read) = std::fs::read_dir(claude.join("projects")) {
        for project in read.flatten() {
            let file = project.path().join(&name);
            if is_plain_file(&file) {
                return Some(file);
            }
        }
    }
    let codex = env("CODEX_HOME")
        .filter(|d| !d.is_empty())
        .map_or_else(|| home.join(".codex"), PathBuf::from);
    find_suffix(&codex.join("sessions"), &format!("-{name}"), 3)
}

/// The files of the log file `name` ([`super::log_name`]) in Gitoodo's log folder of this
/// computer (`GITOODO_LOG_DIR` and the platform's folder by `env`), oldest first: the named file
/// itself, and for a current file (`dispatcher.jsonl`) also its rotated generations (`.N` …
/// `.1`), so a worker gets the hours before the last rotation too. Plain files only, no symlink.
#[must_use]
pub fn log_files(name: &str, env: &dyn Fn(&str) -> Option<String>) -> Vec<(PathBuf, String)> {
    let Some(name) = super::log_name(name) else {
        return Vec::new();
    };
    let Ok(dir) = crate::paths::log_dir_for(crate::paths::Platform::current(), env) else {
        return Vec::new();
    };
    let rotated = name
        .rsplit_once('.')
        .is_some_and(|(_, tail)| tail.bytes().all(|b| b.is_ascii_digit()));
    let mut out: Vec<(u32, String)> = Vec::new();
    if rotated {
        out.push((0, name));
    } else if let Ok(read) = std::fs::read_dir(&dir) {
        let prefix = format!("{name}.");
        for entry in read.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file == name {
                out.push((0, file));
            } else if let Some(n) = file
                .strip_prefix(&prefix)
                .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|n| n.parse::<u32>().ok())
            {
                out.push((n, file));
            }
        }
    }
    // Oldest first: the highest generation, the current file last.
    out.sort_by(|a, b| {
        let key = |n: u32| if n == 0 { u32::MAX } else { u32::MAX - 1 - n };
        key(a.0).cmp(&key(b.0))
    });
    out.into_iter()
        .map(|(_, file)| (dir.join(&file), file))
        .filter(|(path, _)| is_plain_file(path))
        .collect()
}

fn find_suffix(dir: &Path, suffix: &str, depth: usize) -> Option<PathBuf> {
    let read = std::fs::read_dir(dir).ok()?;
    let mut dirs = Vec::new();
    for entry in read.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_file() && entry.file_name().to_string_lossy().ends_with(suffix) {
            return Some(path);
        }
        if kind.is_dir() && depth > 0 {
            dirs.push(path);
        }
    }
    dirs.into_iter()
        .find_map(|d| find_suffix(&d, suffix, depth - 1))
}

fn is_plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// `git` in `copy`, its stdout; `None` when it fails.
fn git(copy: &Path, args: &[&str], stdin: Option<&[u8]>) -> Option<Vec<u8>> {
    use std::io::Write as _;
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(copy)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let input = input.to_vec();
        std::thread::spawn(move || {
            let _ = pipe.write_all(&input);
        });
    }
    let out = child.wait_with_output().ok()?;
    // `check-ignore` ends with 1 when nothing is ignored.
    (out.status.success() || out.status.code() == Some(1)).then_some(out.stdout)
}

fn nul_list(bytes: &[u8]) -> BTreeSet<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// The agent context files ([`super::CONTEXT_FILES`]) at the top of the working copy `copy` that
/// git ignores (#2509): a repository that keeps its rules only locally. They go into every
/// worktree like the repository's list of files for every worker. A symlink counts only when it
/// can be followed and leads directly to another plain context file in the same folder
/// (`AGENTS.md -> CLAUDE.md`, #2544): the worker gets that file's content under the link's name; a reference
/// file ([`context_reference`], Windows) carries its source's content the same way. A tracked
/// file, a folder and any other symlink (out of the folder, to another file, a chain, a dangling
/// link) are left out.
#[must_use]
pub fn ignored_context_files(copy: &Path) -> Vec<String> {
    let names: Vec<&str> = super::CONTEXT_FILES
        .iter()
        .copied()
        .filter(|name| {
            let path = copy.join(name);
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                return false;
            };
            // Windows can expose the link and its stored target while denying traversal.
            meta.is_file()
                || (meta.file_type().is_symlink() && context_link(copy, name) && path.is_file())
        })
        .collect();
    ignored_context_names(copy, &names)
}

fn ignored_context_names(copy: &Path, names: &[&str]) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    let list: Vec<u8> = names
        .iter()
        .flat_map(|name| name.bytes().chain(std::iter::once(0)))
        .collect();
    let ignored = git(copy, &["check-ignore", "-z", "--stdin"], Some(&list))
        .map(|b| nul_list(&b))
        .unwrap_or_default();
    names
        .iter()
        .copied()
        .filter(|name| ignored.contains(*name))
        .map(str::to_owned)
        .collect()
}

/// Endings of a template the repository tracks for a local file it ignores (`local-secrets.env`
/// next to `local-secrets.env.example`).
const TEMPLATE_SUFFIXES: [&str; 4] = [".example", ".sample", ".template", ".dist"];

/// Most suggestions shown at once.
const MAX_SUGGESTED: usize = 10;

/// Local files of the working copy `copy` workers most likely need but would not get (#2542): a
/// file git ignores and the repository has a tracked template of (`x.env` for `x.env.example`),
/// present here (a symlink to a file counts), not yet in `listed`. Reads no content.
#[must_use]
pub fn suggested_repo_files(copy: &Path, listed: &[String]) -> Vec<String> {
    let Some(tracked) = git(copy, &["ls-files", "-z"], None).map(|b| nul_list(&b)) else {
        return Vec::new();
    };
    let candidates: Vec<String> = tracked
        .iter()
        .filter_map(|path| {
            TEMPLATE_SUFFIXES
                .iter()
                .find_map(|suffix| path.strip_suffix(suffix))
        })
        .filter(|local| {
            !local.is_empty()
                && !local.ends_with('/')
                && !tracked.contains(*local)
                && !listed.iter().any(|l| l == local)
                && std::fs::metadata(copy.join(local)).is_ok_and(|m| m.is_file())
        })
        .map(str::to_owned)
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let list: Vec<u8> = candidates
        .iter()
        .flat_map(|rel| rel.bytes().chain(std::iter::once(0)))
        .collect();
    let ignored = git(
        copy,
        &["check-ignore", "-z", "--no-index", "--stdin"],
        Some(&list),
    )
    .map(|b| nul_list(&b))
    .unwrap_or_default();
    let mut out: Vec<String> = candidates
        .into_iter()
        .filter(|rel| ignored.contains(rel))
        .collect();
    out.dedup();
    out.truncate(MAX_SUGGESTED);
    out
}

/// Largest reference file ([`context_reference`]): a longer file is a context file of its own.
const MAX_REFERENCE: u64 = 256;

/// The text of a reference file that stands for the context file `target` of the same folder
/// where no symlink can be made (Windows, #2547): `@CLAUDE.md`, the import line the agents know.
#[must_use]
pub fn reference_text(target: &str) -> String {
    format!("@{target}\n")
}

/// The context file a reference file `name` at the top of `copy` stands for (#2547): a short plain
/// file whose only content is `@<file>` ([`reference_text`]) naming another context file of the
/// same folder that is a plain file and no reference itself. A worker gets that file's content
/// under the reference's name, like for a symlink.
#[must_use]
pub fn context_reference(copy: &Path, name: &str) -> Option<String> {
    let path = copy.join(name);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_REFERENCE {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let target = referenced(&text)?;
    if target == name || !super::CONTEXT_FILES.contains(&target) {
        return None;
    }
    let to = copy.join(target);
    let plain = std::fs::symlink_metadata(&to).is_ok_and(|m| m.is_file());
    // No chain: the target must be a context file of its own.
    let chained = std::fs::read_to_string(&to)
        .ok()
        .filter(|t| t.len() as u64 <= MAX_REFERENCE)
        .is_some_and(|t| referenced(&t).is_some());
    (plain && !chained).then(|| target.to_owned())
}

/// The file a reference text names (`@CLAUDE.md`), surrounding white space allowed.
fn referenced(text: &str) -> Option<&str> {
    let name = text.trim().strip_prefix('@')?;
    super::CONTEXT_FILES.iter().copied().find(|c| *c == name)
}

/// The file whose content goes to the worker as `rel` of `root`, with its size: a reference file
/// of the context files carries its source's content (#2547), any other file its own.
fn carried(root: &Path, rel: &str, size: u64) -> (PathBuf, u64) {
    (!rel.contains('/'))
        .then(|| context_reference(root, rel))
        .flatten()
        .and_then(|target| {
            let source = root.join(target);
            std::fs::metadata(&source).ok().map(|m| (source, m.len()))
        })
        .unwrap_or_else(|| (root.join(rel), size))
}

/// Whether the symlink `name` at the top of `copy` points straight at another context file in the
/// same folder that is a plain file, not a link itself (#2544).
fn context_link(copy: &Path, name: &str) -> bool {
    context_link_target(copy, name).is_some_and(|file| {
        std::fs::symlink_metadata(copy.join(&file)).is_ok_and(|m| m.is_file())
            && context_reference(copy, &file).is_none()
    })
}

fn context_link_target(copy: &Path, name: &str) -> Option<String> {
    use std::path::Component;
    let target = std::fs::read_link(copy.join(name)).ok()?;
    let file = target.file_name()?.to_str()?;
    if file == name || !super::CONTEXT_FILES.contains(&file) {
        return None;
    }
    let folder = target.parent().unwrap_or_else(|| Path::new(""));
    let same = folder.components().all(|c| c == Component::CurDir)
        || (target.is_absolute()
            && matches!(
                (folder.canonicalize(), copy.canonicalize()),
                (Ok(a), Ok(b)) if a == b
            ));
    same.then(|| file.to_owned())
}

/// The opened root of a local checkout. Reads use this directory even if its name moves.
#[derive(Debug)]
pub struct LocalContextDirectory {
    path: PathBuf,
    directory: std::fs::File,
}

impl LocalContextDirectory {
    pub(crate) fn open(path: PathBuf) -> std::io::Result<Self> {
        #[cfg(unix)]
        let directory = {
            use nix::fcntl::{OFlag, open};
            use nix::sys::stat::Mode;
            let flags = OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
            std::fs::File::from(open(&path, flags, Mode::empty())?)
        };
        #[cfg(windows)]
        let directory = {
            use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            const FILE_SHARE_READ_WRITE: u32 = 3;
            // Keep the directory locked against deletion or replacement while the handle lives.
            let directory = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)?;
            let meta = directory.metadata()?;
            if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(std::io::Error::other(
                    "checkout path is not a regular directory",
                ));
            }
            directory
        };
        Ok(Self { path, directory })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Check the pathname that Git uses before relying on its answer.
    pub(crate) fn still_at_path(&self) -> bool {
        let (Ok(opened), Ok(current)) = (
            self.directory.metadata(),
            std::fs::symlink_metadata(&self.path),
        ) else {
            return false;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            current.is_dir() && (current.dev(), current.ino()) == (opened.dev(), opened.ino())
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt as _;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            opened.is_dir()
                && current.is_dir()
                && current.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        }
    }
}

/// Read ignored rules and their single-hop aliases from the inspected checkout.
pub(crate) fn local_context_contents<'a>(
    copy: &'a LocalContextDirectory,
    names: &[&str],
) -> impl Iterator<Item = (String, std::io::Result<String>)> + use<'a> {
    let names = if copy.still_at_path() {
        ignored_context_names(copy.path(), names)
    } else {
        Vec::new()
    };
    names.into_iter().filter_map(|name| {
        read_local_context(copy, &name)
            .transpose()
            .map(|result| (name, result))
    })
}

fn read_local_context(copy: &LocalContextDirectory, name: &str) -> std::io::Result<Option<String>> {
    let path = copy.path();
    let meta = match std::fs::symlink_metadata(path.join(name)) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let target = context_link_target(path, name);
    if !meta.is_file() && target.is_none() {
        return Ok(None);
    }
    let text = match read_plain_context(copy, target.as_deref().unwrap_or(name)) {
        Err(error) if target.is_some() && error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None);
        }
        result => result?,
    };
    let reference = (text.len() as u64 <= MAX_REFERENCE)
        .then(|| referenced(&text))
        .flatten();
    if target.is_some() && reference.is_some() {
        return Ok(None);
    }
    if let Some(reference) = reference.filter(|target| *target != name)
        && std::fs::symlink_metadata(path.join(reference)).is_ok_and(|meta| meta.is_file())
    {
        let content = read_plain_context(copy, reference)?;
        if content.len() as u64 > MAX_REFERENCE || referenced(&content).is_none() {
            return Ok(Some(content));
        }
    }
    Ok(Some(text))
}

/// Maximum local text opened for the settings view, independent of the worker input limit.
const MAX_CONTEXT_DISPLAY_BYTES: u64 = 1024 * 1024;

fn read_plain_context(copy: &LocalContextDirectory, name: &str) -> std::io::Result<String> {
    use std::io::Read as _;

    #[cfg(unix)]
    let file = {
        use nix::fcntl::{OFlag, openat};
        use nix::sys::stat::Mode;
        let flags = OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC;
        std::fs::File::from(openat(&copy.directory, name, flags, Mode::empty())?)
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(copy.path().join(name))?;
        if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(std::io::Error::other("context path is a reparse point"));
        }
        file
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::other("context path is not a regular file"));
    }
    let too_large = || std::io::Error::other("context file exceeds the 1 MiB display limit");
    if metadata.len() > MAX_CONTEXT_DISPLAY_BYTES {
        return Err(too_large());
    }
    let mut text = String::new();
    file.take(MAX_CONTEXT_DISPLAY_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_CONTEXT_DISPLAY_BYTES {
        return Err(too_large());
    }
    Ok(text)
}

/// Files below `dir` (relative to `root`, `/`-separated); symlinks, `.git` and nested
/// repositories are left out. Stops after `max` files.
fn walk(root: &Path, dir: &Path, depth: usize, max: usize, out: &mut Vec<(String, u64)>) {
    if depth > MAX_DEPTH || out.len() >= max {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if out.len() >= max {
            return;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let name = entry.file_name();
        if name.to_string_lossy().eq_ignore_ascii_case(".git") {
            continue;
        }
        if meta.is_dir() {
            if entry.path().join(".git").exists() {
                continue;
            }
            walk(root, &entry.path(), depth + 1, max, out);
        } else if meta.is_file()
            && let Some(rel) = relative(root, &entry.path())
        {
            out.push((rel, meta.len()));
        }
    }
}

fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_str().map(str::to_owned))
        .collect::<Option<_>>()?;
    Some(parts.join("/"))
}

/// `rel` (relative to `copy`) when it exists inside the copy, follows no symlink out of it and is
/// a file or a folder. A symlink is followed only for a path the repository releases by name
/// (`released`, #2542): to a plain file of the copy's owner that is no SSH file, so a local
/// secrets file kept elsewhere and linked into the copy reaches the workers too.
fn existing(copy: &Path, root: &Path, rel: &str, released: bool) -> Option<(PathBuf, bool)> {
    let path = copy.join(rel);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() {
        return (released && linked_file(root, &path)).then_some((path, false));
    }
    let real = path.canonicalize().ok()?;
    if !real.starts_with(root) {
        return None;
    }
    Some((path, meta.is_dir()))
}

/// Whether the symlink `link` leads to a plain file of the owner of `root` that is no SSH file.
fn linked_file(root: &Path, link: &Path) -> bool {
    let Ok(target) = link.canonicalize() else {
        return false;
    };
    let Ok(meta) = std::fs::metadata(&target) else {
        return false;
    };
    if !meta.is_file() || crate::carry::safety::ssh_path(&target.to_string_lossy()) {
        return false;
    }
    let in_ssh = target.components().any(|c| c.as_os_str() == ".ssh");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let owner = std::fs::metadata(root).map(|m| m.uid()).ok();
        !in_ssh && owner == Some(meta.uid())
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        !in_ssh
    }
}

/// Whether `rel` in `copy` is a symlink (for the worker's message: why it did not come).
fn is_link(copy: &Path, rel: &str) -> bool {
    std::fs::symlink_metadata(copy.join(rel)).is_ok_and(|m| m.file_type().is_symlink())
}

/// Gitoodo's own log files of `named`, one by one (`log:dispatcher.jsonl`, #1411), each with its
/// rotated generations below `<FOLDER>/logs/`.
fn add_logs(
    out: &mut Resolved,
    named: &[Named],
    env: &dyn Fn(&str) -> Option<String>,
    add: &dyn Fn(&mut Resolved, PathBuf, String, u64) -> bool,
) {
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for item in named {
        let Named::Log(name) = item else { continue };
        let (mut files, mut bytes) = (0, 0);
        for (file, base) in log_files(name, env) {
            let Ok(size) = std::fs::metadata(&file).map(|m| m.len()) else {
                continue;
            };
            let dest = format!("{FOLDER}/logs/{base}");
            if !taken.insert(dest.clone()) {
                continue;
            }
            if !add(out, file, dest, size) {
                break;
            }
            files += 1;
            bytes += size;
        }
        if files > 0 {
            out.items.push(Item {
                named: super::shown(item),
                dest: format!("{FOLDER}/logs/{name}"),
                kind: Kind::File,
                files,
                bytes,
            });
        }
    }
}

/// The named inputs `named` in the working copy `copy` and the session folders of `home`, up to
/// `limit` bytes (a worker here: no limit). Paths not found are left out; a path relative to the
/// folder of another named input counts too (`data/meta.tsv` next to `.work/research/data/txt/`).
#[must_use]
pub fn resolve(
    copy: &Path,
    home: &Path,
    named: &[Named],
    limit: u64,
    env: &dyn Fn(&str) -> Option<String>,
) -> Resolved {
    resolve_listed(copy, home, named, &[], limit, env)
}

/// [`resolve`] with the repository's own list of files for every worktree (#1583) after what the
/// issue names. A file named like a credential, or a symlink, is taken only when that list names
/// its exact path.
#[must_use]
pub fn resolve_listed(
    copy: &Path,
    home: &Path,
    named: &[Named],
    listed: &[String],
    limit: u64,
    env: &dyn Fn(&str) -> Option<String>,
) -> Resolved {
    let mut all = named.to_vec();
    for path in listed {
        let item = Named::Path(path.clone());
        if !all.contains(&item) {
            all.push(item);
        }
    }
    resolve_released(copy, home, &all, listed, limit, env)
}

/// Only `named`, with the repository's list of files for every worktree as the release of
/// credentials and symlinks (`gitoodo worker input`, #2542): a worker that asks for a released
/// file gets it, without every other listed file again.
#[must_use]
pub fn resolve_released(
    copy: &Path,
    home: &Path,
    named: &[Named],
    listed: &[String],
    limit: u64,
    env: &dyn Fn(&str) -> Option<String>,
) -> Resolved {
    let mut out = Resolved::default();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let add = |out: &mut Resolved, source: PathBuf, dest: String, size: u64| -> bool {
        if out.entries.len() >= MAX_FILES || out.total.saturating_add(size) > limit {
            out.too_large = true;
            return false;
        }
        out.total += size;
        out.entries.push(super::Entry { source, dest, size });
        true
    };
    // Sessions first: they are named explicitly by id.
    for item in named {
        let Named::Session(id) = item else { continue };
        let Some(file) = session_file(home, id, env) else {
            continue;
        };
        let Ok(size) = std::fs::metadata(&file).map(|m| m.len()) else {
            continue;
        };
        let dest = format!("{FOLDER}/sessions/{id}.jsonl");
        if add(&mut out, file, dest.clone(), size) {
            out.items.push(Item {
                named: format!("{id}.jsonl"),
                dest,
                kind: Kind::Session,
                files: 1,
                bytes: size,
            });
        }
    }
    add_logs(&mut out, named, env, &add);
    let Ok(root) = copy.canonicalize() else {
        return out;
    };
    let paths: Vec<&str> = named
        .iter()
        .filter_map(|n| match n {
            Named::Path(p) => Some(p.as_str()),
            Named::Session(_) | Named::Log(_) => None,
        })
        .collect();
    // Direct hits first, then paths relative to the folders of the direct hits.
    let mut found: Vec<(String, String, bool)> = Vec::new();
    let mut anchors: Vec<String> = Vec::new();
    let mut missing = Vec::new();
    for rel in &paths {
        let released = listed.iter().any(|l| l == rel);
        match existing(copy, &root, rel, released) {
            Some((_, dir)) => {
                found.push(((*rel).to_owned(), (*rel).to_owned(), dir));
                let mut parent = if dir {
                    Some(*rel)
                } else {
                    rel.rsplit_once('/').map(|(p, _)| p)
                };
                while let Some(p) = parent {
                    if !anchors.iter().any(|a| a == p) {
                        anchors.push(p.to_owned());
                    }
                    parent = p.rsplit_once('/').map(|(up, _)| up);
                }
            }
            None => {
                if is_link(copy, rel) {
                    out.linked.push((*rel).to_owned());
                }
                missing.push(*rel);
            }
        }
    }
    for rel in missing {
        if let Some((at, dir)) = anchors.iter().find_map(|a| {
            let joined = format!("{a}/{rel}");
            existing(copy, &root, &joined, false).map(|(_, dir)| (joined, dir))
        }) {
            found.push((rel.to_owned(), at, dir));
        }
    }
    // Inside a folder that is named too: counted once, with the folder.
    let folders: Vec<String> = found.iter().filter(|f| f.2).map(|f| f.1.clone()).collect();
    found.retain(|(_, at, _)| {
        !folders
            .iter()
            .any(|f| f != at && at.starts_with(&format!("{f}/")))
    });
    for (as_named, at, dir) in found {
        let mut files = Vec::new();
        if dir {
            walk(&root, &root.join(&at), 0, MAX_FILES + 1, &mut files);
        } else if let Ok(meta) = std::fs::metadata(copy.join(&at)) {
            files.push((at.clone(), meta.len()));
        }
        // What git carries is in the worktree already.
        let tracked = git(&root, &["ls-files", "-z", "--", &at], None)
            .map(|b| nul_list(&b))
            .unwrap_or_default();
        files.retain(|(rel, _)| !tracked.contains(rel) && !taken.contains(rel));
        if files.is_empty() {
            continue;
        }
        let list: Vec<u8> = files
            .iter()
            .flat_map(|(rel, _)| rel.bytes().chain(std::iter::once(0)))
            .collect();
        let ignored = git(&root, &["check-ignore", "-z", "--stdin"], Some(&list))
            .map(|b| nul_list(&b))
            .unwrap_or_default();
        let (mut count, mut bytes, mut in_place) = (0, 0, false);
        for (rel, size) in files {
            if (crate::carry::safety::credential_store_name(&rel)
                || crate::carry::safety::ssh_path(&rel)
                || rel.split('/').any(|p| p == ".ssh"))
                && !listed.contains(&rel)
            {
                out.secret.push(rel);
                continue;
            }
            let dest = if ignored.contains(&rel) {
                in_place = true;
                rel.clone()
            } else {
                format!("{FOLDER}/files/{rel}")
            };
            if !super::valid_dest(&dest) {
                continue;
            }
            let (source, size) = carried(&root, &rel, size);
            taken.insert(rel.clone());
            if !add(&mut out, source, dest, size) {
                break;
            }
            count += 1;
            bytes += size;
        }
        if count == 0 {
            continue;
        }
        let shown = if in_place {
            at.clone()
        } else {
            format!("{FOLDER}/files/{at}")
        };
        out.items.push(Item {
            named: as_named,
            dest: if dir { format!("{shown}/") } else { shown },
            kind: if dir { Kind::Folder } else { Kind::File },
            files: count,
            bytes,
        });
    }
    out
}
