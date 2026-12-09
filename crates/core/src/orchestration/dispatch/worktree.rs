//! Worktree naming and management (spec 7.2). Names are pure; create and remove run `git`.

use crate::hygiene::sessions::{BASE_CONFIG_KEY, is_session_branch};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Longest slug in a branch name.
pub const MAX_SLUG: usize = 40;

/// Lowercase ascii words joined by single dashes, at most [`MAX_SLUG`] characters, never
/// starting or ending with a dash; `issue` when nothing usable is left.
#[must_use]
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut dash = true;
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    out.truncate(MAX_SLUG);
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "issue".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// `<prefix>/<n>-<short-title>`.
#[must_use]
pub fn branch_name(prefix: &str, number: u64, title: &str) -> String {
    format!("{prefix}/{number}-{}", slug(title))
}

/// `<root>/<repo>/<segment>`; `repo` is the repo's short name (last path segment). Issues use
/// their plain number (`<n>`); pull requests use `pr-<n>` so GitLab `#N` and `!N` never collide.
#[must_use]
pub fn worktree_path_for(root: &Path, repo: &str, item: crate::work_key::WorkItem) -> PathBuf {
    let short = repo.rsplit('/').next().unwrap_or(repo);
    root.join(short).join(item.worktree_segment())
}

/// `<root>/<repo>/<n>`; `repo` is the repo's short name (last path segment).
#[must_use]
pub fn worktree_path(root: &Path, repo: &str, number: u64) -> PathBuf {
    worktree_path_for(root, repo, crate::work_key::WorkItem::Issue(number))
}

/// Expands a leading `~/` with `home`.
#[must_use]
pub fn expand_home(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if path == "~" => home.to_path_buf(),
        None => PathBuf::from(path),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WorktreeError {
    #[error("git {args} failed: {stderr}")]
    Git { args: String, stderr: String },
    #[error("cannot run git: {0}")]
    Spawn(String),
    #[error("cannot create the folder {0}")]
    Folder(String),
}

/// The connected account for git calls that may fetch (#755): in a partial clone a checkout
/// lacks file contents. They are fetched beforehand with the token through
/// [`crate::token_git::prefetch_missing`] (a scratch git directory, never the clone's own
/// configuration); the checkout itself then runs without any credential.
pub struct Auth<'a> {
    pub user: &'a str,
    pub token: &'a crate::secrets::Token,
    /// The `gitoodo` binary that answers git's askpass prompt.
    pub askpass: &'a Path,
    /// Explicit remote address built from the account (never the clone's `origin`).
    pub url: &'a str,
}

fn git(repo: &Path, args: &[&str]) -> Result<String, WorktreeError> {
    let mut command = Command::new("git");
    // Hooks of the repository run here: they never see a service token.
    crate::token_git::drop_tokens(&mut command);
    let out = command
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| WorktreeError::Spawn(e.to_string()))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(WorktreeError::Git {
            args: args.join(" "),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        })
    }
}

/// The arguments of a worker machine's own fetch of `base` ([`own_access_fetch`], #2068). The
/// machine's configured credential helpers are cleared: even a non-interactive helper can fail
/// in a service without a desktop. No credential or askpass prompt may interrupt the fallback.
#[must_use]
pub fn own_access_fetch_args(remote: &str, base: &str) -> Vec<String> {
    OWN_ACCESS_CONFIG
        .iter()
        .chain(&["fetch", "--quiet", remote, base])
        .map(|a| (*a).to_owned())
        .collect()
}

/// The configuration in front of every git call with a worker machine's own access
/// ([`own_access_fetch_args`], the satellite's clone).
pub const OWN_ACCESS_CONFIG: [&str; 6] = [
    "-c",
    "credential.helper=",
    "-c",
    "credential.interactive=false",
    "-c",
    "core.askPass=",
];

/// The environment of a worker machine's own git access ([`own_access_fetch`]): no terminal
/// prompt, no sign-in window of a credential manager. Set ones are `(name, Some(value))`,
/// removed ones `(name, None)`.
pub const OWN_ACCESS_ENV: [(&str, Option<&str>); 5] = [
    ("GIT_TERMINAL_PROMPT", Some("0")),
    ("GCM_INTERACTIVE", Some("never")),
    ("GIT_ASKPASS", None),
    ("SSH_ASKPASS", None),
    // git's English texts, so the reason below finds its `fatal:` line.
    ("LC_ALL", Some("C")),
];

/// `git` for a worker machine's own access to the forge: [`OWN_ACCESS_ENV`], no stdin, and no
/// token of a service. The caller adds [`OWN_ACCESS_CONFIG`] (or [`own_access_fetch_args`]).
#[must_use]
pub fn own_access_git() -> Command {
    let mut command = Command::new("git");
    crate::token_git::drop_tokens(&mut command);
    for (name, value) in OWN_ACCESS_ENV {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    command.stdin(std::process::Stdio::null());
    command
}

/// The worker machine's own `git fetch origin <base>` (#965, the fallback when no copy came from
/// the main host): without credential helpers and never interactive, so it fails at once
/// in a service without a terminal (#2068) and its reason is git's last `fatal:` line, not
/// every line a credential manager wrote.
fn own_access_fetch(repo: &Path, base: &str) -> Result<(), WorktreeError> {
    // A branch created since the clone has no tracking ref yet. Its only configured
    // remote is still the right fetch source, even after a rename.
    let remotes = git(repo, &["remote"])?;
    let mut names = remotes.lines();
    let remote = match (names.next(), names.next()) {
        (Some(only), None) => only.to_owned(),
        _ => crate::hygiene::scan::remote_of(repo, base),
    };
    let out = own_access_git()
        .arg("-C")
        .arg(repo)
        .args(own_access_fetch_args(&remote, base))
        .output()
        .map_err(|e| WorktreeError::Spawn(e.to_string()))?;
    if out.status.success() {
        return Ok(());
    }
    Err(WorktreeError::Git {
        args: format!("fetch {remote} {base}"),
        stderr: short_reason(&String::from_utf8_lossy(&out.stderr)),
    })
}

/// The line of git's error output that says why: the last `fatal:` (or `error:`) line, else the
/// last non-empty one. A credential manager's own complaints before it are left out.
#[must_use]
pub fn short_reason(stderr: &str) -> String {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines
        .iter()
        .rev()
        .find(|l| l.starts_with("fatal:"))
        .or_else(|| lines.iter().rev().find(|l| l.starts_with("error:")))
        .or_else(|| lines.last())
        .map_or_else(String::new, |l| (*l).to_owned())
}

/// Fetches what the checkout of `rev` lacks with `auth`, so the checkout needs no token.
fn prefetch(repo: &Path, rev: &str, auth: Option<&Auth<'_>>) -> Result<(), WorktreeError> {
    let Some(auth) = auth else { return Ok(()) };
    crate::token_git::prefetch_missing(repo, rev, auth.url, (auth.user, auth.token, auth.askpass))
        .map(drop)
        .map_err(|e| WorktreeError::Git {
            args: format!("fetch the file contents of {rev}"),
            stderr: e.to_string(),
        })
}

/// Whether `path` is already a registered worktree of `repo`.
fn registered(repo: &Path, path: &Path) -> Result<bool, WorktreeError> {
    let list = git(repo, &["worktree", "list", "--porcelain"])?;
    let want = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    Ok(list
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .any(|p| std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p)) == want))
}

/// Creates the worktree for `branch` at `path` from `origin/<base>`, or reuses
/// it when `path` is already registered (a restarted worker keeps its work). An existing branch
/// without worktree is checked out as it is.
///
/// `fetch` runs a plain `git fetch origin <base>` with the host's own git credentials: only for a
/// satellite, which holds no token. The dispatcher fetches before with the connected account
/// (`worker_pr::fetch_base`) and passes `false` (#385).
///
/// # Errors
/// A failing `git` call or an unusable folder.
pub fn create(
    repo: &Path,
    path: &Path,
    branch: &str,
    base: &str,
    fetch: bool,
) -> Result<(), WorktreeError> {
    create_as(repo, path, branch, base, fetch, None)
}

/// [`create`], with the checkout authenticated as `auth` (#755): a partial clone fetches the
/// file contents of the new worktree from `origin` while checking it out.
///
/// # Errors
/// A failing `git` call or an unusable folder.
pub fn create_as(
    repo: &Path,
    path: &Path,
    branch: &str,
    base: &str,
    fetch: bool,
    auth: Option<&Auth<'_>>,
) -> Result<(), WorktreeError> {
    if path.exists() && registered(repo, path)? {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| WorktreeError::Folder(parent.display().to_string()))?;
    }
    if fetch {
        own_access_fetch(repo, base)?;
    }
    let target = path.to_string_lossy();
    let exists = git(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_ok();
    if exists {
        prefetch(repo, &format!("refs/heads/{branch}"), auth)?;
        git(repo, &["worktree", "add", &target, branch])?;
    } else {
        let start = format!("{}/{base}", crate::hygiene::scan::remote_of(repo, base));
        prefetch(repo, &start, auth)?;
        git(repo, &["worktree", "add", "-b", branch, &target, &start])?;
        if is_session_branch(branch) {
            let key = format!("branch.{branch}.{BASE_CONFIG_KEY}");
            git(repo, &["config", "--local", &key, base])?;
        }
    }
    Ok(())
}

/// Creates a detached worktree at `start` (for example `origin/<branch>` of a person's pull
/// request), never creating, moving, or checking out any local branch in `repo`.
///
/// # Errors
/// A failing `git` call or an unusable folder.
pub fn create_detached_at(
    repo: &Path,
    path: &Path,
    start: &str,
    auth: Option<&Auth<'_>>,
) -> Result<(), WorktreeError> {
    if path.exists() && registered(repo, path)? {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| WorktreeError::Folder(parent.display().to_string()))?;
    }
    let target = path.to_string_lossy();
    prefetch(repo, start, auth)?;
    git(repo, &["worktree", "add", "--detach", &target, start])?;
    Ok(())
}

/// Folder name of a clone's spare worktree (#1424), beside the worktrees of its repository
/// (`<root>/<repo>/.gitoodo-spare`). Not a number and on no issue branch: hygiene leaves it alone.
pub const SPARE_NAME: &str = ".gitoodo-spare";

/// The spare worktree beside the worktree `path` (`<root>/<repo>/<n>`).
#[must_use]
pub fn spare_path(path: &Path) -> Option<PathBuf> {
    path.parent().map(|parent| parent.join(SPARE_NAME))
}

/// Spares a thread of this process works on: a start never takes one that is being made, and
/// two starts never take the same.
static SPARES_BUSY: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Holds a spare for this thread until dropped.
struct SpareHeld(PathBuf);

impl SpareHeld {
    fn claim(spare: &Path) -> Option<Self> {
        let mut busy = SPARES_BUSY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if busy.iter().any(|p| p == spare) {
            return None;
        }
        busy.push(spare.to_path_buf());
        Some(Self(spare.to_path_buf()))
    }
}

impl Drop for SpareHeld {
    fn drop(&mut self) {
        SPARES_BUSY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|p| p != &self.0);
    }
}

/// Makes the worktree of `branch` at `path` from the clone's spare worktree `spare` (#1424): a
/// checkout of every file costs seconds where creating files is slow (Windows), while moving the
/// spare and switching it to the branch writes only the files that differ from the spare's
/// commit. An existing local branch is checked out as it is, else `branch` is created from
/// `origin/<base>` as [`create`] does it (same reflog, same upstream). `false` when there is no
/// usable spare (missing, being made, of another clone, not clean) or a step failed: nothing is
/// left at `path` then, and the caller cuts the worktree with [`create`].
#[must_use]
pub fn take_spare(repo: &Path, spare: &Path, path: &Path, branch: &str, base: &str) -> bool {
    if path.exists() || !spare.is_dir() {
        return false;
    }
    let Some(_held) = SpareHeld::claim(spare) else {
        return false;
    };
    if !registered(repo, spare).unwrap_or(false) {
        return false;
    }
    // Only an untouched spare: a half-made one (a crash while it was checked out) shows missing
    // files and goes.
    let clean = git(
        spare,
        &["status", "--porcelain", "--untracked-files=normal"],
    )
    .is_ok_and(|text| text.trim().is_empty());
    if !clean {
        discard(repo, spare);
        return false;
    }
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    let (from, to) = (spare.to_string_lossy(), path.to_string_lossy());
    if git(repo, &["worktree", "move", &from, &to]).is_err() {
        return false;
    }
    let local = git(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_ok();
    let start = format!("{}/{base}", crate::hygiene::scan::remote_of(repo, base));
    let switched = if local {
        git(path, &["switch", "--quiet", branch])
    } else {
        git(path, &["switch", "--quiet", "--create", branch, &start])
    };
    if switched.is_err() {
        discard(repo, path);
        return false;
    }
    true
}

/// Makes the spare worktree `spare` of `repo`, detached at `origin/<base>`, when there is none
/// (#1424), so the next start in this clone takes it ([`take_spare`]). `Ok(false)` when one is
/// there or being made.
///
/// # Errors
/// A failing `git` call; nothing is left at `spare` then.
pub fn make_spare(repo: &Path, spare: &Path, base: &str) -> Result<bool, WorktreeError> {
    if spare.exists() {
        return Ok(false);
    }
    let Some(_held) = SpareHeld::claim(spare) else {
        return Ok(false);
    };
    if let Some(parent) = spare.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| WorktreeError::Folder(parent.display().to_string()))?;
    }
    // A spare whose folder went is still registered and would block its name.
    let _ = git(repo, &["worktree", "prune"]);
    let target = spare.to_string_lossy();
    let made = git(
        repo,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            &target,
            &format!("{}/{base}", crate::hygiene::scan::remote_of(repo, base)),
        ],
    );
    if made.is_err() {
        discard(repo, spare);
    }
    made.map(|_| true)
}

/// Removes the worktree at `path` of `repo`, registered or not.
fn discard(repo: &Path, path: &Path) {
    crate::checkout_files::remove(path);
    let _ = git(
        repo,
        &["worktree", "remove", "--force", &path.to_string_lossy()],
    );
    if path.exists() {
        let _ = std::fs::remove_dir_all(path);
    }
    let _ = git(repo, &["worktree", "prune"]);
}

/// The git directory shared by the worktrees of `worktree`'s clone (a guarded worker or session
/// may write it besides its own folder); `None` when git cannot say.
#[must_use]
pub fn common_git_dir(worktree: &Path) -> Option<PathBuf> {
    let text = git(
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// Removes the worktree (also with local changes: the sweeper only asks after the PR merged or
/// the lease was abandoned) and prunes stale entries. A worktree that is already gone is fine.
///
/// # Errors
/// A failing `git` call.
pub fn remove(repo: &Path, path: &Path) -> Result<(), WorktreeError> {
    // Its checkout files go first, also when git leaves the folder behind.
    crate::checkout_files::remove(path);
    if path.exists() && registered(repo, path)? {
        git(
            repo,
            &["worktree", "remove", "--force", &path.to_string_lossy()],
        )?;
    }
    git(repo, &["worktree", "prune"])?;
    Ok(())
}

/// Whether the worktree at `path` holds no work of its own: no changed or new files and no
/// commit that no remote branch has. A missing folder holds nothing.
///
/// # Errors
/// A failing `git` call.
pub fn untouched(path: &Path) -> Result<bool, WorktreeError> {
    if !path.exists() {
        return Ok(true);
    }
    if !git(path, &["status", "--porcelain"])?.trim().is_empty() {
        return Ok(false);
    }
    let ahead = git(path, &["rev-list", "--count", "HEAD", "--not", "--remotes"])?;
    Ok(ahead.trim() == "0")
}

/// Whether the worktree at `path` changes a file against `base` (#1880): an uncommitted or new
/// file, or a commit that changes a file against the merge base with the remote base branch. An empty
/// commit changes nothing. A missing folder changes nothing.
///
/// # Errors
/// A failing `git` call, e.g. when the remote base branch is unknown.
pub fn changes_against(path: &Path, base: &str) -> Result<bool, WorktreeError> {
    let remote = crate::hygiene::scan::remote_of(path, base);
    changes_against_revision(path, &format!("{remote}/{base}"))
}

/// Checks worktree changes against a specific base revision, typically the commit just fetched.
///
/// # Errors
/// A failing git call, including an unknown base revision in a clean worktree.
pub fn changes_against_revision(path: &Path, base: &str) -> Result<bool, WorktreeError> {
    if !path.exists() {
        return Ok(false);
    }
    if !git(path, &["status", "--porcelain"])?.trim().is_empty() {
        return Ok(true);
    }
    differs(path, &format!("{base}...HEAD"))
}

/// Whether the `git diff` range names a file.
///
/// # Errors
/// A failing git call, e.g. an unknown revision.
pub fn differs(path: &Path, range: &str) -> Result<bool, WorktreeError> {
    let files = git(
        path,
        &["diff", "--name-only", "--end-of-options", range, "--"],
    )?;
    Ok(!files.trim().is_empty())
}

/// Deletes the local branch of a merged issue from `repo`'s clone (force: a squash or rebase
/// merge leaves the branch looking unmerged). A branch that is already gone is fine.
///
/// # Errors
/// A failing `git` call other than a missing branch.
pub fn delete_branch(repo: &Path, branch: &str) -> Result<(), WorktreeError> {
    if git(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .is_err()
    {
        return Ok(());
    }
    git(repo, &["branch", "-D", branch])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_access_does_not_run_an_inherited_credential_helper() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let mut child = own_access_git()
            .current_dir(dir.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", dir.path().join("no-global-config"))
            .args([
                "-c",
                "credential.helper=!echo inherited-helper-was-called >&2",
            ])
            .args(OWN_ACCESS_CONFIG)
            .args(["credential", "fill"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"protocol=https\nhost=forge.invalid\n\n")
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success());
        assert!(!stderr.contains("inherited-helper-was-called"), "{stderr}");
        assert!(
            stderr.contains("terminal prompts disabled")
                || stderr.contains("unable to get password from user"),
            "{stderr}"
        );
    }

    /// #2068: a worker machine's own fetch clears credential helpers and never asks anyone.
    #[test]
    fn the_own_fetch_never_prompts() {
        assert_eq!(
            own_access_fetch_args("origin", "dev"),
            [
                "-c",
                "credential.helper=",
                "-c",
                "credential.interactive=false",
                "-c",
                "core.askPass=",
                "fetch",
                "--quiet",
                "origin",
                "dev"
            ]
        );
        let command = own_access_git();
        let envs: Vec<_> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        for (name, value) in [
            ("GIT_TERMINAL_PROMPT", Some("0")),
            ("GCM_INTERACTIVE", Some("never")),
            ("GIT_ASKPASS", None),
            ("SSH_ASKPASS", None),
        ] {
            assert!(
                envs.contains(&(name.to_owned(), value.map(str::to_owned))),
                "{name}: {envs:?}"
            );
        }
    }

    /// The reason of a failed own fetch is git's own last word, not a credential manager's lines.
    #[test]
    fn the_reason_is_the_last_fatal_line() {
        let stderr = "fatal: Unable to persist credentials with the 'wincredman' credential store.\n\
                      See https://aka.ms/gcm/credstores for more information.\n\
                      bash: /dev/tty: No such device or address\n\
                      error: failed to execute prompt script (exit code 1)\n\
                      fatal: could not read Username for 'http://forge:3300': No such file or directory\n";
        assert_eq!(
            short_reason(stderr),
            "fatal: could not read Username for 'http://forge:3300': No such file or directory"
        );
        assert_eq!(short_reason("error: one\n\n"), "error: one");
        assert_eq!(short_reason("warning\nlast words\n"), "last words");
        assert_eq!(short_reason(""), "");
    }

    #[test]
    fn slug_table() {
        for (title, want) in [
            ("Fix the Login Bug", "fix-the-login-bug"),
            ("  --Hello,   World!!  ", "hello-world"),
            ("Ärger mit Ümlauten", "rger-mit-mlauten"),
            ("###", "issue"),
            ("", "issue"),
            ("a/b\\c:d", "a-b-c-d"),
            (&"x".repeat(80), &"x".repeat(MAX_SLUG)),
            (
                "word-word-word-word-word-word-word-word-word",
                "word-word-word-word-word-word-word-word",
            ),
        ] {
            assert_eq!(slug(title), want, "{title}");
        }
        // Truncation never leaves a trailing dash.
        let s = slug(&format!("{} y", "x".repeat(MAX_SLUG - 1)));
        assert!(!s.ends_with('-') && s.len() <= MAX_SLUG, "{s}");
    }

    #[test]
    fn names_and_paths() {
        assert_eq!(
            branch_name("gitoodo", 306, "Dispatcher with PTY host"),
            "gitoodo/306-dispatcher-with-pty-host"
        );
        assert_eq!(
            worktree_path(Path::new("/h/gitoodo/worktrees"), "silvio/gitoodo", 306),
            PathBuf::from("/h/gitoodo/worktrees/gitoodo/306")
        );
        let home = Path::new("/h");
        assert_eq!(expand_home("~/g/w", home), PathBuf::from("/h/g/w"));
        assert_eq!(expand_home("/abs", home), PathBuf::from("/abs"));
        assert_eq!(expand_home("~", home), PathBuf::from("/h"));
    }

    fn run(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    /// A clone of a repository with two commits on `dev`, the second one adding `two.txt`.
    fn clone_with_history(tmp: &Path) -> PathBuf {
        let origin = tmp.join("origin");
        let clone = tmp.join("clone");
        std::fs::create_dir_all(&origin).unwrap();
        run(&origin, &["init", "-q", "-b", "dev"]);
        std::fs::write(origin.join("one.txt"), "1").unwrap();
        run(&origin, &["add", "-A"]);
        run(&origin, &["commit", "-q", "-m", "one"]);
        run(
            tmp,
            &[
                "clone",
                "-q",
                &origin.to_string_lossy(),
                &clone.to_string_lossy(),
            ],
        );
        std::fs::write(origin.join("two.txt"), "2").unwrap();
        run(&origin, &["add", "-A"]);
        run(&origin, &["commit", "-q", "-m", "two"]);
        clone
    }

    fn rev(dir: &Path, what: &str) -> String {
        git(dir, &["rev-parse", what]).unwrap().trim().to_owned()
    }

    #[test]
    fn own_session_facts_keep_the_base_used_to_create_the_worktree() {
        use crate::hygiene::sessions::{Place, find_own};

        let tmp = tempfile::tempdir().unwrap();
        let clone = clone_with_history(tmp.path());
        let root = tmp.path().join("worktrees");
        let path = root.join("app/session-1");
        let branch = "agent-session/1";
        create(&clone, &path, branch, "dev", true).unwrap();

        // Even when the repository's new default is unavailable, this session has a base.
        let place = Place {
            root: &root,
            base: "new-default",
        };
        let clean = find_own(&clone, &path, Some(branch), &place).unwrap();
        assert!(clean.facts.known);
        assert_eq!(clean.facts.unique_commits, 0);

        run(&path, &["commit", "--allow-empty", "-m", "own work"]);
        let edited = find_own(&clone, &path, Some(branch), &place).unwrap();
        assert!(edited.facts.known);
        assert_eq!(edited.facts.unique_commits, 1);
    }

    #[test]
    fn start_from_a_renamed_remote_fetches_its_target() {
        let tmp = tempfile::tempdir().unwrap();
        let clone = clone_with_history(tmp.path());
        run(&clone, &["remote", "rename", "origin", "upstream"]);
        let path = tmp.path().join("worker");
        run(&tmp.path().join("origin"), &["branch", "develop"]);
        create(&clone, &path, "gitoodo/7-x", "develop", true).unwrap();
        assert!(path.join("two.txt").exists());
        assert_eq!(rev(&path, "HEAD"), rev(&clone, "upstream/develop"));
        assert!(!changes_against(&path, "develop").unwrap());
    }

    /// #1424: a start takes the clone's spare worktree instead of checking out every file, and
    /// ends up exactly where [`create`] would: the branch at `origin/<base>`, with the same
    /// reflog (hygiene reads it, #1813) and upstream; the spare's folder is gone.
    #[test]
    fn a_start_takes_the_spare_worktree_and_ends_up_as_a_new_cut_would() {
        let tmp = tempfile::tempdir().unwrap();
        let clone = clone_with_history(tmp.path());
        let path = worktree_path(&tmp.path().join("wt"), "owner/app", 7);
        let spare = spare_path(&path).unwrap();
        assert_eq!(spare, tmp.path().join("wt/app").join(SPARE_NAME));
        assert!(make_spare(&clone, &spare, "dev").unwrap());
        assert!(!make_spare(&clone, &spare, "dev").unwrap(), "one is there");
        // The base moves on after the spare was made: the switch brings the new file.
        run(&clone, &["fetch", "-q", "origin"]);
        assert!(!spare.join("two.txt").exists());

        assert!(take_spare(&clone, &spare, &path, "gitoodo/7-x", "dev"));
        assert!(!spare.exists());
        assert!(path.join("two.txt").exists());
        assert_eq!(rev(&path, "HEAD"), rev(&clone, "origin/dev"));
        let head = git(&path, &["symbolic-ref", "HEAD"]).unwrap();
        assert_eq!(head.trim(), "refs/heads/gitoodo/7-x");
        let reflog = git(
            &clone,
            &[
                "reflog",
                "show",
                "--format=%gs",
                "refs/heads/gitoodo/7-x",
                "--",
            ],
        )
        .unwrap();
        assert_eq!(reflog.trim(), "branch: Created from origin/dev");
        let upstream = git(&path, &["rev-parse", "--abbrev-ref", "@{upstream}"]).unwrap();
        assert_eq!(upstream.trim(), "origin/dev");
        assert!(untouched(&path).unwrap(), "a fresh worktree holds no work");
        // The worktree is registered where it is now: a second cut reuses it.
        create(&clone, &path, "gitoodo/7-x", "dev", false).unwrap();
        // Without a spare there is nothing to take.
        let other = worktree_path(&tmp.path().join("wt"), "owner/app", 8);
        assert!(!take_spare(&clone, &spare, &other, "gitoodo/8-y", "dev"));
        assert!(!other.exists());
    }

    /// #1424: an existing local branch (taken over from the forge) is checked out as it is.
    #[test]
    fn the_spare_checks_out_an_existing_branch_as_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let clone = clone_with_history(tmp.path());
        run(&clone, &["branch", "gitoodo/9-z", "origin/dev"]);
        let path = worktree_path(&tmp.path().join("wt"), "owner/app", 9);
        let spare = spare_path(&path).unwrap();
        make_spare(&clone, &spare, "dev").unwrap();
        run(&clone, &["fetch", "-q", "origin"]);
        assert!(take_spare(&clone, &spare, &path, "gitoodo/9-z", "dev"));
        let head = git(&path, &["symbolic-ref", "HEAD"]).unwrap();
        assert_eq!(head.trim(), "refs/heads/gitoodo/9-z");
        assert!(!path.join("two.txt").exists(), "the branch as it was");
    }

    /// #1424: a spare that is not clean (a crash while it was made, a file put there) or of
    /// another clone is never taken; a touched one goes, and the start cuts its worktree anew.
    #[test]
    fn a_touched_or_foreign_spare_is_not_taken() {
        let tmp = tempfile::tempdir().unwrap();
        let clone = clone_with_history(tmp.path());
        let path = worktree_path(&tmp.path().join("wt"), "owner/app", 7);
        let spare = spare_path(&path).unwrap();
        make_spare(&clone, &spare, "dev").unwrap();
        std::fs::remove_file(spare.join("one.txt")).unwrap();
        assert!(!take_spare(&clone, &spare, &path, "gitoodo/7-x", "dev"));
        assert!(!spare.exists() && !path.exists());
        create(&clone, &path, "gitoodo/7-x", "dev", false).unwrap();
        assert!(path.join("one.txt").exists());

        // A folder of that name that this clone does not know stays as it is.
        let other = clone_with_history(&tmp.path().join("other"));
        make_spare(&other, &spare, "dev").unwrap();
        let next = worktree_path(&tmp.path().join("wt"), "owner/app", 8);
        assert!(!take_spare(&clone, &spare, &next, "gitoodo/8-y", "dev"));
        assert!(spare.join("one.txt").exists() && !next.exists());
    }

    #[test]
    fn close_checks_the_fetched_base_even_when_both_base_refs_are_stale() {
        let tmp = tempfile::tempdir().unwrap();
        let clone = clone_with_history(tmp.path());
        run(&clone, &["fetch", "--refmap=", "origin", "refs/heads/dev"]);
        let base = rev(&clone, "FETCH_HEAD");
        run(&clone, &["switch", "-qc", "worker", &base]);

        assert!(changes_against(&clone, "dev").unwrap());
        assert!(!changes_against_revision(&clone, &base).unwrap());
        std::fs::write(clone.join("local.txt"), "undelivered").unwrap();
        assert!(changes_against_revision(&clone, &base).unwrap());
        run(&clone, &["add", "local.txt"]);
        run(&clone, &["commit", "-qm", "local work"]);
        assert!(changes_against_revision(&clone, &base).unwrap());
    }

    #[test]
    fn create_reuse_and_remove_in_a_temp_repo() {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("origin");
        let clone = tmp.path().join("clone");
        std::fs::create_dir_all(&origin).unwrap();
        run(&origin, &["init", "-q", "-b", "dev"]);
        run(&origin, &["commit", "-q", "--allow-empty", "-m", "init"]);
        let ok = Command::new("git")
            .arg("clone")
            .arg("-q")
            .arg(&origin)
            .arg(&clone)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok);

        let path = worktree_path(&tmp.path().join("wt"), "owner/app", 7);
        let branch = branch_name("gitoodo", 7, "Add thing");
        create(&clone, &path, &branch, "dev", true).unwrap();
        assert!(path.join(".git").exists());
        let head = git(&path, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap();
        assert_eq!(head.trim(), "gitoodo/7-add-thing");

        assert!(untouched(&path).unwrap(), "a fresh worktree holds no work");
        // #1880: an empty commit changes nothing against the base, a new file does.
        run(
            &path,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "close #7 as delivered",
            ],
        );
        assert!(!changes_against(&path, "dev").unwrap(), "an empty commit");
        assert!(changes_against(&path, "nope").is_err(), "an unknown base");
        // A second call reuses the worktree and keeps uncommitted work.
        std::fs::write(path.join("work.txt"), "wip").unwrap();
        assert!(!untouched(&path).unwrap(), "a new file is work");
        assert!(
            changes_against(&path, "dev").unwrap(),
            "an uncommitted file"
        );
        create(&clone, &path, &branch, "dev", false).unwrap();
        assert!(path.join("work.txt").exists());

        run(&path, &["add", "work.txt"]);
        run(
            &path,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "commit",
                "-q",
                "-m",
                "wip",
            ],
        );
        assert!(!untouched(&path).unwrap(), "a commit no remote has is work");
        assert!(
            changes_against(&path, "dev").unwrap(),
            "the commit adds a file"
        );
        assert!(
            untouched(&tmp.path().join("gone")).unwrap(),
            "no folder, no work"
        );

        remove(&clone, &path).unwrap();
        assert!(!path.exists());
        // Removing again is fine, and the branch can be checked out into a new worktree.
        remove(&clone, &path).unwrap();
        create(&clone, &path, &branch, "dev", false).unwrap();
        assert!(path.exists());

        // After a merge the worktree and then the branch go; a missing branch is fine.
        remove(&clone, &path).unwrap();
        delete_branch(&clone, &branch).unwrap();
        assert!(
            git(
                &clone,
                &["rev-parse", "--verify", &format!("refs/heads/{branch}")]
            )
            .is_err()
        );
        delete_branch(&clone, &branch).unwrap();
    }

    #[test]
    fn create_works_for_every_target_branch_and_a_renamed_remote() {
        for (default, base, remote) in [
            ("main", "main", "origin"),
            ("master", "master", "origin"),
            ("trunk", "trunk", "origin"),
            ("main", "develop", "origin"),
            ("main", "dev", "origin"),
            ("trunk", "trunk", "upstream"),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let forge = tmp.path().join("forge");
            let clone = tmp.path().join("clone");
            std::fs::create_dir_all(&forge).unwrap();
            run(&forge, &["init", "-q", "-b", default]);
            if base != default {
                run(&forge, &["commit", "--allow-empty", "-qm", "default"]);
                run(&forge, &["switch", "-qc", base]);
            }
            std::fs::write(forge.join("hello.txt"), base).unwrap();
            run(&forge, &["add", "-A"]);
            run(&forge, &["commit", "-q", "-m", "init"]);
            run(&forge, &["switch", "-q", default]);
            run(
                tmp.path(),
                &[
                    "clone",
                    "-q",
                    &forge.to_string_lossy(),
                    &clone.to_string_lossy(),
                ],
            );
            if remote != "origin" {
                run(&clone, &["remote", "rename", "origin", remote]);
            }
            let path = tmp.path().join("worker");
            create(&clone, &path, "gitoodo/7-x", base, true).unwrap();
            assert_eq!(
                std::fs::read_to_string(path.join("hello.txt")).unwrap(),
                base
            );
            assert!(!changes_against(&path, base).unwrap());
            std::fs::write(path.join("hello.txt"), "edited").unwrap();
            assert!(changes_against(&path, base).unwrap());
        }
    }
}
