//! Local working copies the dispatcher works in (an existing copy in a projects folder, else
//! `<dispatch.clone_root>/<repo name>`, #427): what is there for an
//! active repository, and creating a missing one with the account connected in Gitoodo.
//!
//! The clone authenticates exactly like `gitoodo worker push` ([`crate::token_git::hardened`]): the token
//! reaches the single `git clone` child through `GIT_ASKPASS`, so the stored `origin` is the plain
//! account URL and no token lands in `.git/config`, a file, a log or an error text.

use crate::secrets::Token;
use crate::worker_pr::WorkerPrError;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What is found at a repository's clone folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folder {
    /// Nothing at that path.
    Absent,
    /// An empty folder.
    Empty,
    /// The top of a git repository, with its `origin` URL if one is set.
    Repo { origin: Option<String> },
    /// Anything else: a file, a non-empty folder that is not a repository of its own.
    Other,
}

/// State of the clone of one active repository, as the setup assistant shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CloneState {
    /// No clone yet; it can be created.
    Missing,
    /// A clone of this repository.
    Ready,
    /// A clone of another repository; left as it is. `remote` has any credentials removed.
    Foreign { remote: String },
    /// A repository without `origin`; left as it is.
    NoOrigin,
    /// The path holds something that is not a repository; left as it is.
    NotRepo,
}

/// Decides the state from what is on disk. Only a missing clone may be created; everything else
/// is reported and never overwritten.
#[must_use]
pub fn decide(folder: &Folder, base_url: &str, full_name: &str) -> CloneState {
    match folder {
        Folder::Absent | Folder::Empty => CloneState::Missing,
        Folder::Other => CloneState::NotRepo,
        Folder::Repo { origin: None } => CloneState::NoOrigin,
        Folder::Repo {
            origin: Some(remote),
        } => {
            if same_repo(remote, base_url, full_name) {
                CloneState::Ready
            } else {
                CloneState::Foreign {
                    remote: strip_userinfo(remote),
                }
            }
        }
    }
}

/// Host (lower case, without user and port) and path (without slashes and `.git`) of a remote,
/// for `https://…`, `ssh://…` and scp-like `user@host:path`.
fn host_and_path(remote: &str) -> Option<(String, String)> {
    let remote = remote.trim();
    let (host, path) = if let Some((_, rest)) = remote.split_once("://") {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        (authority, path)
    } else {
        let (authority, path) = remote.split_once(':')?;
        if authority.contains('/') {
            return None;
        }
        (authority, path)
    };
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split_once(':').map_or(host, |(h, _)| h);
    if host.is_empty() {
        return None;
    }
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    Some((host.to_ascii_lowercase(), path.to_ascii_lowercase()))
}

/// The web host git uses for an account origin (a GitHub account may carry the API host).
fn web_host(host: String) -> String {
    if host == "api.github.com" {
        "github.com".to_owned()
    } else {
        host
    }
}

/// `remote` points at `full_name` on the account's server, over any protocol.
#[must_use]
pub fn same_repo(remote: &str, base_url: &str, full_name: &str) -> bool {
    let (Some((host, path)), Some((base_host, base_path))) =
        (host_and_path(remote), host_and_path(base_url))
    else {
        return false;
    };
    if web_host(host) != web_host(base_host) {
        return false;
    }
    let name = full_name.trim_matches('/').to_ascii_lowercase();
    // A server below a path prefix (`https://host/git`) is reached over ssh without it.
    path == name || (!base_path.is_empty() && path == format!("{base_path}/{name}"))
}

/// The remote as shown to the user: credentials in `https://user:secret@host` are removed.
pub(crate) fn strip_userinfo(remote: &str) -> String {
    match url::Url::parse(remote) {
        Ok(mut parsed) if matches!(parsed.scheme(), "http" | "https") => {
            let _ = parsed.set_username("");
            let _ = parsed.set_password(None);
            parsed.to_string()
        }
        _ => remote.to_owned(),
    }
}

/// Clone folder of `full_name`, as the dispatcher uses it: `<clone_root>/<owner>/<repo>` (#592),
/// the layout developers keep their clones in. Clones made earlier as `<clone_root>/<repo>` are
/// still found, since [`resolve`] searches the clone folder by `origin`.
#[must_use]
pub fn clone_dir(clone_root: &str, home: &Path, full_name: &str) -> PathBuf {
    let root = crate::orchestration::dispatch::worktree::expand_home(clone_root, home);
    full_name
        .split('/')
        .filter(|part| !part.is_empty() && *part != "." && *part != "..")
        .fold(root, |dir, part| dir.join(part))
}

/// Where the working copy of a repository comes from (#427).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CopySource {
    /// The path the user set for this repo.
    Override,
    /// Found in one of the projects folders by its `origin`.
    Found,
    /// `<clone_root>/<name>`: the place a missing copy is cloned to.
    CloneRoot,
}

/// The folder the dispatcher uses as the source of worktrees for one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalCopy {
    pub path: PathBuf,
    pub source: CopySource,
}

/// Deepest level below a projects folder that is searched for repositories.
pub const MAX_DISCOVERY_DEPTH: usize = 6;

/// Folders never searched: build output and dependencies (hidden folders are skipped as well).
const SKIPPED_DIRS: [&str; 3] = ["node_modules", "target", "vendor"];

/// `origin` URL of the plain repository at `dir` (its `.git` is a folder), read from the config
/// file without starting `git`. `None` for no repository, a linked worktree or submodule (`.git`
/// is a file), or a repository without `origin`.
pub(crate) fn plain_repo_origin(dir: &Path) -> Option<Option<String>> {
    let git = dir.join(".git");
    if !std::fs::symlink_metadata(&git).ok()?.is_dir() {
        return None;
    }
    let config = std::fs::read_to_string(git.join("config")).unwrap_or_default();
    let mut in_origin = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            let section = line.split_whitespace().collect::<Vec<_>>().join(" ");
            in_origin = section.eq_ignore_ascii_case("[remote \"origin\"]");
        } else if in_origin
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("url")
        {
            return Some(Some(value.trim().to_owned()).filter(|v| !v.is_empty()));
        }
    }
    Some(None)
}

/// Searches `roots` (recursively, at most [`MAX_DISCOVERY_DEPTH`] levels) for a working copy of
/// `full_name` on the server `base_url`: a repository whose `origin` points there over https or
/// ssh. A foreign or missing `origin` is no match; hidden folders, `node_modules`, `target`, linked
/// worktrees and the inside of a repository are not searched. With several matches the shallowest
/// (then alphabetically first) wins. Blocking; reads no more than directory entries and
/// `.git/config` files.
#[must_use]
pub fn discover(roots: &[PathBuf], base_url: &str, full_name: &str) -> Option<PathBuf> {
    let mut best: Option<(usize, PathBuf)> = None;
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        if let Some(origin) = plain_repo_origin(&dir) {
            if origin.is_some_and(|o| same_repo(&o, base_url, full_name))
                && best.as_ref().is_none_or(|(d, p)| (depth, &dir) < (*d, p))
            {
                best = Some((depth, dir));
            }
            continue;
        }
        if depth >= MAX_DISCOVERY_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || SKIPPED_DIRS.contains(&name.as_ref()) {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push((entry.path(), depth + 1));
            }
        }
    }
    best.map(|(_, path)| path)
}

/// The one place that says which folder holds the working copy of `full_name`: the repo's own
/// path (`local_path`), else a copy found in `projects_folders` or the clone folder (matched by
/// `origin`, #592), else `<clone_root>/<owner>/<repo>` (where a missing copy is cloned).
/// Blocking (see [`discover`]).
#[must_use]
pub fn resolve(
    local_path: Option<&str>,
    projects_folders: &[String],
    clone_root: &str,
    home: &Path,
    base_url: &str,
    full_name: &str,
) -> LocalCopy {
    use crate::orchestration::dispatch::worktree::expand_home;
    if let Some(path) = local_path.map(str::trim).filter(|p| !p.is_empty()) {
        return LocalCopy {
            path: expand_home(path, home),
            source: CopySource::Override,
        };
    }
    let mut roots: Vec<PathBuf> = projects_folders
        .iter()
        .map(|f| f.trim())
        .filter(|f| !f.is_empty())
        .map(|f| expand_home(f, home))
        .collect();
    let clone_root_dir = expand_home(clone_root.trim(), home);
    if !clone_root.trim().is_empty() && !roots.contains(&clone_root_dir) {
        roots.push(clone_root_dir);
    }
    match discover(&roots, base_url, full_name) {
        Some(path) => LocalCopy {
            path,
            source: CopySource::Found,
        },
        None => LocalCopy {
            path: clone_dir(clone_root, home, full_name),
            source: CopySource::CloneRoot,
        },
    }
}

/// One `git` call without credentials, prompts or discovery above `dir`.
fn git_out(dir: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    if let Some(parent) = dir.parent() {
        command.env("GIT_CEILING_DIRECTORIES", parent);
    }
    let output = command.output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Looks at `dir` (blocking: runs `git`).
#[must_use]
pub fn inspect(dir: &Path) -> Folder {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return Folder::Absent;
    };
    if !meta.is_dir() {
        return Folder::Other;
    }
    match std::fs::read_dir(dir).map(|mut entries| entries.next().is_none()) {
        Ok(true) => return Folder::Empty,
        Ok(false) => {}
        Err(_) => return Folder::Other,
    }
    // Only a repository whose top is `dir` itself counts; a folder inside another one does not.
    match git_out(dir, &["rev-parse", "--show-cdup"]) {
        Some(cdup) if cdup.is_empty() => Folder::Repo {
            origin: git_out(dir, &["config", "--get", "remote.origin.url"])
                .filter(|o| !o.is_empty()),
        },
        _ => Folder::Other,
    }
}

/// Upper bound of the tracked paths [`tracked_files`] returns; larger trees are cut there.
pub const TRACKED_FILES_LIMIT: usize = 20_000;

/// The tracked paths of the working copy `dir` (`git ls-files`), relative to its top, at most
/// [`TRACKED_FILES_LIMIT`]; `None` when `dir` is not the top of a repository. Local only, no
/// network (blocking: runs `git`).
#[must_use]
pub fn tracked_files(dir: &Path) -> Option<Vec<String>> {
    if !matches!(inspect(dir), Folder::Repo { .. }) {
        return None;
    }
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(["ls-files", "-z"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let output = command.output().ok()?;
    output.status.success().then(|| {
        split_ls_files(
            &String::from_utf8_lossy(&output.stdout),
            TRACKED_FILES_LIMIT,
        )
    })
}

/// Splits `git ls-files -z` output into at most `limit` non-empty paths.
#[must_use]
pub fn split_ls_files(out: &str, limit: usize) -> Vec<String> {
    out.split('\0')
        .filter(|p| !p.is_empty())
        .take(limit)
        .map(str::to_owned)
        .collect()
}

/// Arguments of the clone: no credential helper, a partial clone without file contents
/// (`--filter=blob:none`, #755: git fetches the contents a checkout or a worker needs from
/// `origin` on demand), optionally borrowing objects from a local copy of the same repository
/// (`--reference-if-able`, which git skips when that folder is gone), progress on stderr, the
/// plain URL and the target folder.
///
/// A borrowed object that later disappears from the reference is fetched again from `origin`, the
/// promisor remote of the partial clone.
#[must_use]
pub fn clone_args(url: &str, dest: &Path, reference: Option<&Path>) -> Vec<String> {
    let mut args: Vec<String> = [
        "-c",
        "credential.helper=",
        "-c",
        "core.askPass=",
        "clone",
        "--progress",
        "--filter=blob:none",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if let Some(reference) = reference {
        args.push("--reference-if-able".to_owned());
        args.push(reference.to_string_lossy().into_owned());
    }
    args.extend(["--".to_owned(), url.to_owned()]);
    args.push(dest.to_string_lossy().into_owned());
    args
}

/// How far a clone is, folded from git's progress lines into one share of 0-100 that never goes
/// back. A partial clone runs two transfers: commits and trees, then the file contents of the
/// checkout (a second "Receiving objects"); each part is weighted by what it usually costs.
#[derive(Debug, Default, Clone)]
pub struct CloneProgress {
    /// The first transfer reached 100 %.
    first_done: bool,
    /// The checkout's transfer started.
    second: bool,
    percent: u8,
}

impl CloneProgress {
    /// Takes one progress line (`Receiving objects:  45% (450/1000)`); returns the new share when
    /// it grew.
    pub fn line(&mut self, line: &str) -> Option<u8> {
        let line = line.trim();
        let line = line.strip_prefix("remote:").map_or(line, str::trim);
        let (phase, rest) = line.split_once(':')?;
        let pct: u32 = rest.trim().split('%').next()?.trim().parse().ok()?;
        let pct = pct.min(100);
        let (from, to): (u32, u32) = match phase.trim() {
            "Receiving objects" => {
                if self.first_done && pct < 100 {
                    self.second = true;
                }
                if pct == 100 {
                    self.first_done = true;
                }
                if self.second { (60, 90) } else { (0, 50) }
            }
            "Resolving deltas" if self.second => (90, 95),
            "Resolving deltas" => (50, 60),
            "Updating files" => (95, 100),
            _ => return None,
        };
        let now = u8::try_from(from + (to - from) * pct / 100).unwrap_or(100);
        (now > self.percent).then(|| {
            self.percent = now;
            now
        })
    }
}

/// Clones `url` into `dest` with `token` (see the module docs and [`clone_args`]); creates the
/// parent folders. `on_progress` gets the share done (0-100) whenever it grows. Dropping the
/// future kills git; the caller then removes the half-made folder.
///
/// # Errors
/// `Git` with git's output (the token removed) when the folder cannot be made or the clone fails.
pub async fn clone_with_progress(
    url: &str,
    dest: &Path,
    reference: Option<&Path>,
    credentials: (&str, &Token, &Path),
    mut on_progress: impl FnMut(u8) + Send,
) -> Result<(), WorkerPrError> {
    use crate::worker_pr::explain_git_failure;
    use tokio::io::AsyncReadExt as _;
    let token = credentials.1;
    if let Some(parent) = dest.parent() {
        // Blocking, but a few directory entries at most.
        std::fs::create_dir_all(parent)
            .map_err(|e| WorkerPrError::Git(format!("cannot create {}: {e}", parent.display())))?;
    }
    // The hardened token route (no hooks, no system or global configuration, only the address's
    // transport, askpass only for its host); the new folder has no configuration of its own yet.
    let mut command = crate::token_git::hardened(url, credentials)?;
    command.args(clone_args(url, dest, reference));
    let mut child = tokio::process::Command::from(command)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| WorkerPrError::Git(format!("cannot run git: {e}")))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| WorkerPrError::Git("cannot read git's output".to_owned()))?;
    let mut progress = CloneProgress::default();
    let mut text = String::new();
    let mut pending = String::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = stderr
            .read(&mut buf)
            .await
            .map_err(|e| WorkerPrError::Git(format!("cannot read git's output: {e}")))?;
        if n == 0 {
            break;
        }
        pending.push_str(&String::from_utf8_lossy(&buf[..n]));
        // Progress lines end in a carriage return while they update, in a newline when done.
        while let Some(at) = pending.find(['\r', '\n']) {
            let line: String = pending.drain(..=at).collect();
            if let Some(now) = progress.line(&line) {
                on_progress(now);
            } else if !line.trim().is_empty() && text.len() < 8192 {
                text.push_str(line.trim_end());
                text.push('\n');
            }
        }
    }
    text.push_str(&pending);
    let status = child
        .wait()
        .await
        .map_err(|e| WorkerPrError::Git(format!("cannot run git: {e}")))?;
    if status.success() {
        on_progress(100);
        Ok(())
    } else {
        let text = text.replace(token.expose(), "***");
        Err(WorkerPrError::Git(explain_git_failure(text.trim())))
    }
}

/// Clones `url` into `dest` with `token` (see the module docs); creates the parent folders.
///
/// # Errors
/// `Git` with git's output (the token removed) when the folder cannot be made or the clone fails.
pub async fn clone(
    url: &str,
    dest: &Path,
    user: &str,
    token: &Token,
    askpass: &Path,
) -> Result<(), WorkerPrError> {
    clone_with_progress(url, dest, None, (user, token, askpass), |_| {}).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://git.example";

    fn repo(origin: &str) -> Folder {
        Folder::Repo {
            origin: Some(origin.to_owned()),
        }
    }

    #[test]
    fn only_an_absent_or_empty_folder_is_missing() {
        assert_eq!(decide(&Folder::Absent, BASE, "a/b"), CloneState::Missing);
        assert_eq!(decide(&Folder::Empty, BASE, "a/b"), CloneState::Missing);
        assert_eq!(decide(&Folder::Other, BASE, "a/b"), CloneState::NotRepo);
        assert_eq!(
            decide(&Folder::Repo { origin: None }, BASE, "a/b"),
            CloneState::NoOrigin
        );
    }

    #[test]
    fn origin_of_the_same_repo_is_ready_over_any_protocol() {
        for origin in [
            "https://git.example/a/b.git",
            "https://git.example/a/b",
            "https://bot@GIT.example:443/A/B.git/",
            "git@git.example:a/b.git",
            "ssh://git@git.example:2222/a/b.git",
        ] {
            assert_eq!(
                decide(&repo(origin), BASE, "a/b"),
                CloneState::Ready,
                "{origin}"
            );
        }
        assert!(same_repo(
            "git@github.com:acme/app.git",
            "https://api.github.com",
            "acme/app"
        ));
        assert!(same_repo(
            "https://host/forge/a/b.git",
            "https://host/forge/",
            "a/b"
        ));
        assert!(same_repo("git@host:a/b.git", "https://host/forge", "a/b"));
    }

    #[test]
    fn origin_elsewhere_is_foreign_without_credentials() {
        assert_eq!(
            decide(&repo("https://git.example/a/c.git"), BASE, "a/b"),
            CloneState::Foreign {
                remote: "https://git.example/a/c.git".into()
            }
        );
        assert_eq!(
            decide(&repo("https://u:secret@other.example/a/b.git"), BASE, "a/b"),
            CloneState::Foreign {
                remote: "https://other.example/a/b.git".into()
            }
        );
        assert!(!same_repo("/srv/a/b", BASE, "a/b"));
        assert!(!same_repo("https://git.example/x/a/b.git", BASE, "a/b"));
    }

    #[test]
    fn ls_files_output_splits_on_nul_and_is_capped() {
        assert_eq!(
            split_ls_files("a.rs\0src/b c.ts\0\0", 10),
            vec!["a.rs".to_owned(), "src/b c.ts".to_owned()]
        );
        assert_eq!(split_ls_files("a\0b\0c\0", 2).len(), 2);
        assert!(split_ls_files("", 5).is_empty());
    }

    #[test]
    fn clone_folder_follows_the_dispatcher() {
        let home = Path::new("/home/me");
        assert_eq!(
            clone_dir("~/Developer/repos", home, "acme/app"),
            PathBuf::from("/home/me/Developer/repos/acme/app")
        );
        assert_eq!(
            clone_dir("/srv", home, "../x/./y"),
            PathBuf::from("/srv/x/y"),
            "no path escapes the clone folder"
        );
        assert_eq!(
            clone_dir("/srv/clones", home, "app"),
            PathBuf::from("/srv/clones/app")
        );
    }

    #[test]
    fn clone_never_carries_a_credential_in_arguments() {
        let args = clone_args("https://git.example/a/b.git", Path::new("/c/b"), None);
        assert!(args.contains(&"credential.helper=".to_owned()));
        assert!(args.contains(&"--filter=blob:none".to_owned()), "partial");
        assert!(!args.iter().any(|a| a.starts_with("--reference")));
        assert_eq!(
            args[args.len() - 3..],
            ["--", "https://git.example/a/b.git", "/c/b"]
        );
        let borrowed = clone_args(
            "https://git.example/a/b.git",
            Path::new("/c/b"),
            Some(Path::new("/home/me/src/b")),
        );
        let at = borrowed
            .iter()
            .position(|a| a == "--reference-if-able")
            .unwrap();
        assert_eq!(borrowed[at + 1], "/home/me/src/b");
        assert!(at + 1 < borrowed.len() - 3, "options come before `--`");
    }

    #[test]
    fn clone_progress_folds_both_transfers_into_one_rising_share() {
        let mut p = CloneProgress::default();
        let mut seen = Vec::new();
        for line in [
            "remote: Enumerating objects: 10, done.",
            "Receiving objects:   0% (0/100)",
            "Receiving objects:  50% (50/100)",
            "Receiving objects: 100% (100/100), 1.2 MiB | 3 MiB/s, done.",
            "Resolving deltas: 100% (40/40), done.",
            "Receiving objects:  10% (1/10)",
            "Receiving objects: 100% (10/10), done.",
            "Updating files:  50% (5/10)",
            "Updating files: 100% (10/10), done.",
            "Receiving objects:  20% (2/10)",
        ] {
            if let Some(now) = p.line(line) {
                seen.push(now);
            }
        }
        assert_eq!(seen, vec![25, 50, 60, 63, 90, 97, 100]);
        assert!(p.line("warning: something").is_none());
    }

    #[test]
    fn inspect_tells_folders_apart() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(inspect(&root.path().join("none")), Folder::Absent);
        let empty = root.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert_eq!(inspect(&empty), Folder::Empty);
        let plain = root.path().join("plain");
        std::fs::create_dir(&plain).unwrap();
        std::fs::write(plain.join("x"), "x").unwrap();
        assert_eq!(inspect(&plain), Folder::Other);
        let clone = root.path().join("clone");
        std::fs::create_dir(&clone).unwrap();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&clone)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        git(&["init", "--quiet"]);
        assert_eq!(inspect(&clone), Folder::Repo { origin: None });
        git(&["remote", "add", "origin", "https://git.example/a/b.git"]);
        assert_eq!(inspect(&clone), repo("https://git.example/a/b.git"));
        // A folder inside that repository is not a clone of its own.
        let inner = clone.join("sub");
        std::fs::create_dir(&inner).unwrap();
        std::fs::write(inner.join("x"), "x").unwrap();
        assert_eq!(inspect(&inner), Folder::Other);
    }

    fn git_ok(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn init(dir: &Path, origin: Option<&str>) {
        std::fs::create_dir_all(dir).unwrap();
        git_ok(dir, &["init", "--quiet", "-b", "main"]);
        if let Some(url) = origin {
            git_ok(dir, &["remote", "add", "origin", url]);
        }
    }

    fn resolve_in(root: &Path, own: Option<&str>) -> LocalCopy {
        resolve(
            own,
            &[root.join("projects").display().to_string()],
            &root.join("clones").display().to_string(),
            root,
            BASE,
            "acme/app",
        )
    }

    #[test]
    fn discovery_finds_nested_copies_over_https_and_ssh() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("projects");
        init(&p.join("web/sub/app"), Some("git@git.example:acme/app.git"));
        init(&p.join("other"), Some("https://git.example/acme/other.git"));
        let found = resolve_in(root.path(), None);
        assert_eq!(found.source, CopySource::Found);
        assert_eq!(found.path, p.join("web/sub/app"));
        // The same copy over https is found as well, and the shallowest copy wins.
        init(&p.join("app"), Some("https://git.example/acme/app"));
        assert_eq!(resolve_in(root.path(), None).path, p.join("app"));
    }

    #[test]
    fn foreign_missing_origin_hidden_and_skipped_folders_do_not_match() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path().join("projects");
        init(&p.join("a"), Some("https://other.example/acme/app.git"));
        init(&p.join("b"), None);
        init(
            &p.join("node_modules/x"),
            Some("https://git.example/acme/app.git"),
        );
        init(
            &p.join(".hidden/x"),
            Some("https://git.example/acme/app.git"),
        );
        init(
            &p.join("1/2/3/4/5/6/7"),
            Some("https://git.example/acme/app.git"),
        );
        // A linked worktree (`.git` is a file) is not a copy.
        init(&p.join("main"), Some("https://git.example/acme/app.git"));
        git_ok(
            &p.join("main"),
            &["commit", "--allow-empty", "-m", "i", "--quiet"],
        );
        git_ok(
            &p.join("main"),
            &[
                "worktree",
                "add",
                "-b",
                "w",
                &p.join("wt").to_string_lossy(),
            ],
        );
        std::fs::remove_dir_all(p.join("main")).unwrap();
        let copy = resolve_in(root.path(), None);
        assert_eq!(copy.source, CopySource::CloneRoot);
        assert_eq!(copy.path, root.path().join("clones/acme/app"));
    }

    #[test]
    fn existing_clones_in_the_clone_folder_are_found_by_origin_whatever_their_layout() {
        // #592: a clone made with the earlier `<clone_root>/<repo>` layout, or by hand anywhere
        // below the clone folder, is used instead of cloning a second copy.
        let root = tempfile::tempdir().unwrap();
        init(
            &root.path().join("clones/app"),
            Some("https://git.example/acme/app.git"),
        );
        let copy = resolve_in(root.path(), None);
        assert_eq!(copy.source, CopySource::Found);
        assert_eq!(copy.path, root.path().join("clones/app"));
    }

    #[test]
    fn override_path_wins_over_discovery() {
        let root = tempfile::tempdir().unwrap();
        init(
            &root.path().join("projects/app"),
            Some("git@git.example:acme/app.git"),
        );
        let own = root.path().join("mine/app").display().to_string();
        let copy = resolve_in(root.path(), Some(&own));
        assert_eq!(copy.source, CopySource::Override);
        assert_eq!(copy.path, root.path().join("mine/app"));
        assert_eq!(
            resolve_in(root.path(), Some("  ")).source,
            CopySource::Found
        );
    }

    #[test]
    fn worktrees_leave_the_users_working_copy_untouched() {
        use crate::orchestration::dispatch::worktree;
        let root = tempfile::tempdir().unwrap();
        let upstream = root.path().join("upstream");
        init(&upstream, None);
        git_ok(
            &upstream,
            &["commit", "--allow-empty", "-m", "base", "--quiet"],
        );
        let copy = root.path().join("projects/app");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        git_ok(
            root.path(),
            &[
                "clone",
                "--quiet",
                &upstream.to_string_lossy(),
                &copy.to_string_lossy(),
            ],
        );
        git_ok(
            &copy,
            &[
                "remote",
                "set-url",
                "origin",
                "https://git.example/acme/app.git",
            ],
        );
        // The origin the worktree fetches from is the local upstream via a push-less url rewrite.
        git_ok(
            &copy,
            &[
                "config",
                &format!("url.{}.insteadOf", upstream.display()),
                "https://git.example/acme/app.git",
            ],
        );
        git_ok(&copy, &["checkout", "--quiet", "-b", "feature"]);
        std::fs::write(copy.join("tracked.txt"), "a").unwrap();
        git_ok(&copy, &["add", "tracked.txt"]);
        git_ok(&copy, &["commit", "-m", "t", "--quiet"]);
        std::fs::write(copy.join("tracked.txt"), "dirty").unwrap();
        std::fs::write(copy.join("untracked.txt"), "u").unwrap();
        git_ok(&copy, &["stash", "push", "-u", "-m", "mine", "--quiet"]);
        std::fs::write(copy.join("tracked.txt"), "dirty again").unwrap();
        let state = |d: &Path| {
            (
                git_ok(d, &["rev-parse", "--abbrev-ref", "HEAD"]),
                git_ok(d, &["rev-parse", "HEAD"]),
                git_ok(d, &["status", "--porcelain"]),
                git_ok(d, &["stash", "list"]),
                std::fs::read_to_string(d.join("tracked.txt")).unwrap(),
            )
        };
        let before = state(&copy);
        assert_eq!(before.0, "feature");

        let found = resolve_in(root.path(), None);
        assert_eq!(found.path, copy);
        git_ok(
            &copy,
            &[
                "fetch",
                "--quiet",
                &upstream.to_string_lossy(),
                "+refs/heads/main:refs/remotes/origin/main",
            ],
        );
        let wt = root.path().join("wt/app/7");
        worktree::create(&found.path, &wt, "gitoodo/7-x", "main", false).unwrap();
        assert!(wt.join(".git").exists());
        assert_eq!(
            git_ok(&wt, &["rev-parse", "--abbrev-ref", "HEAD"]),
            "gitoodo/7-x"
        );
        worktree::remove(&found.path, &wt).unwrap();
        assert_eq!(state(&copy), before);
    }
}
