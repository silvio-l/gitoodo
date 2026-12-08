//! What `gitoodo worker push|pr` does for a worker (spec 7.8): push its branch and open the pull
//! request that closes its issue, with the account connected in Gitoodo.
//!
//! The worker never holds a credential. The token stays in this process; for the push it reaches
//! the single `git push` child through `GIT_ASKPASS`, which points at the `gitoodo` binary
//! itself (`gitoodo askpass`): no credential helper, no file, no remote URL, no git config. That
//! child never runs in the worker's repository: [`crate::token_git`] gives it a scratch git
//! directory with its own configuration and only borrows the checkout's objects.

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{ForgeKind, Issue, IssueEdit, IssueKind, NewPull, PullStatus, Repo};
use crate::secrets::Token;
use std::path::Path;
use tokio::process::Command;

/// Environment variables only the `git push` child gets; `gitoodo askpass` reads them.
pub const ASKPASS_USER_ENV: &str = "GITOODO_ASKPASS_USER";
pub const ASKPASS_TOKEN_ENV: &str = "GITOODO_ASKPASS_TOKEN";

/// Names a worker never pushes to or opens a pull request from, whatever the repository's
/// branches are. The repository's own long-lived branches come on top
/// ([`crate::repo_branches::protected`], #2711).
const ALWAYS_PROTECTED: [&str; 1] = ["HEAD"];

#[derive(Debug, thiserror::Error)]
pub enum WorkerPrError {
    /// A request Gitoodo refuses by its own check. The text is Gitoodo's own: fixed words plus
    /// the worker's branch, a URL scheme or a local path, never a forge response or a token, so
    /// it reaches the worker verbatim ([`WorkerPrError::worker_text`]).
    #[error("{0}")]
    Invalid(String),
    /// The worktree holds changes that are not committed (`git status --porcelain` lines, at most
    /// [`UNCOMMITTED_SHOWN`], and how many more), so a pull request would lack them (#2634).
    #[error("{}", uncommitted_text(paths, *more))]
    Uncommitted { paths: Vec<String>, more: usize },
    #[error("git: {0}")]
    Git(String),
    #[error(transparent)]
    Forge(#[from] ForgeError),
}

impl WorkerPrError {
    /// The text a worker may read as it is: `Some` for Gitoodo's own refusals (`Invalid`,
    /// `Uncommitted`), `None` for git's or the forge's output, which may carry response bodies.
    #[must_use]
    pub fn worker_text(&self) -> Option<String> {
        match self {
            Self::Invalid(_) | Self::Uncommitted { .. } => Some(self.to_string()),
            Self::Git(_) | Self::Forge(_) => None,
        }
    }
}

/// How many not committed files [`ensure_committed`] names.
pub const UNCOMMITTED_SHOWN: usize = 10;

/// What a worker reads when its delivery is refused for changes that are not committed: the
/// cause, the fix and the files (`git status --porcelain` lines).
#[must_use]
pub fn uncommitted_text(paths: &[String], more: usize) -> String {
    let tail = if more > 0 {
        format!("\n… and {more} more")
    } else {
        String::new()
    };
    format!(
        "the worktree has changes that are not committed, so the pull request would not contain \
         them; nothing was pushed. Commit your changes (`git add -A && git commit`; first delete \
         files that do not belong to the change or add them to `.gitignore`), then run \
         `gitoodo worker pr` again. Not committed (`??` = new file):\n{}{tail}",
        paths.join("\n")
    )
}

/// The branch is a worker branch: not the base branch, a valid name.
///
/// # Errors
/// `Invalid` with the reason.
pub fn check_branch(branch: &str, base: &str) -> Result<(), WorkerPrError> {
    // The dispatcher checks the repository's protected branches before requesting an update.
    check_protected(branch, [base])
}

/// The branch is a worker branch: not one of the repository's `protected` branches (target,
/// release and default branch, [`crate::repo_branches::protected`]), a valid name.
///
/// # Errors
/// `Invalid` with the reason.
pub fn check_protected(
    branch: &str,
    protected: impl IntoIterator<Item = impl AsRef<str>>,
) -> Result<(), WorkerPrError> {
    let valid = !branch.is_empty()
        && !branch.starts_with(['-', '/'])
        && !branch.contains("..")
        && branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'));
    if !valid {
        return Err(WorkerPrError::Invalid(format!(
            "`{branch}` is not a usable branch name (detached HEAD?)"
        )));
    }
    if ALWAYS_PROTECTED.contains(&branch) || protected.into_iter().any(|p| p.as_ref() == branch) {
        return Err(WorkerPrError::Invalid(format!(
            "refusing to push or open a pull request from `{branch}`; use your issue branch"
        )));
    }
    Ok(())
}

/// HTTPS clone address of `repo`, built from the account's server origin (never from the
/// worktree's `origin`, which may carry another forge or embedded credentials).
///
/// # Errors
/// `Invalid` for a non-http(s) origin or one that carries credentials.
pub fn remote_url(base_url: &str, full_name: &str) -> Result<String, WorkerPrError> {
    let parsed = url::Url::parse(base_url)
        .map_err(|_| WorkerPrError::Invalid("the account address is not a valid URL".into()))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(WorkerPrError::Invalid(
            "the account address must be a plain http(s) origin".into(),
        ));
    }
    // A GitHub account may be stored with its API origin; git talks to the web origin.
    let base = if parsed.host_str() == Some("api.github.com") {
        "https://github.com"
    } else {
        base_url.trim_end_matches('/')
    };
    Ok(format!("{base}/{full_name}.git"))
}

/// Git user name that goes with a token on each forge.
#[must_use]
pub fn push_username(kind: ForgeKind, login: &str) -> String {
    match kind {
        ForgeKind::GitHub => "x-access-token".to_owned(),
        ForgeKind::GitLab => "oauth2".to_owned(),
        ForgeKind::Gitea => login.to_owned(),
    }
}

/// Answer of `gitoodo askpass <prompt>`: git asks `Username for '<url>'` and
/// `Password for '<url>'`. Answers only when the address in the prompt is on `host` (the forge
/// host Gitoodo built the remote address from, [`crate::token_git::ASKPASS_HOST_ENV`]); a
/// prompt for any other host – a redirect, a rewritten address – gets nothing. An empty `host`
/// (a local test server) never matches a prompt with a host.
#[must_use]
pub fn askpass_answer(prompt: &str, user: &str, token: &str, host: &str) -> Option<String> {
    let lower = prompt.to_ascii_lowercase();
    let asked = prompt
        .split('\'')
        .nth(1)
        .map(crate::token_git::askpass_host)
        .unwrap_or_default();
    if host.is_empty() || asked != host.to_ascii_lowercase() {
        return None;
    }
    if lower.starts_with("username") {
        Some(user.to_owned())
    } else if lower.starts_with("password") {
        Some(token.to_owned())
    } else {
        None
    }
}

/// Arguments of the push: an explicit URL, no helper, a fast-forward push of `HEAD` to the branch.
#[must_use]
pub fn push_args(url: &str, branch: &str) -> Vec<String> {
    [
        "-c",
        "credential.helper=",
        "-c",
        "core.askPass=",
        "push",
        "--porcelain",
        url,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .chain([format!("HEAD:refs/heads/{branch}")])
    .collect()
}

/// Arguments of a fetch that refreshes the remote-tracking branch `origin/<base>` from an explicit
/// URL (#385): no helper, nothing stored in the git config, no tags.
#[must_use]
pub fn fetch_base_args(url: &str, base: &str) -> Vec<String> {
    [
        "-c",
        "credential.helper=",
        "-c",
        "core.askPass=",
        "fetch",
        "--no-tags",
        "--quiet",
        url,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .chain([format!("+refs/heads/{base}:refs/remotes/origin/{base}")])
    .collect()
}

/// Fetches the base branch into `origin/<base>` of the clone `dir` with the connected account and
/// returns its head. The token-carrying fetch runs in a [`crate::token_git::Scratch`] directory
/// that shares only the objects of `dir`; `origin/<base>` of `dir` is then moved without token.
///
/// # Errors
/// `Git` with a readable reason (the token removed) when the fetch fails.
pub async fn fetch_base(
    dir: &Path,
    url: &str,
    base: &str,
    credentials: (&str, &Token, &Path),
) -> Result<String, WorkerPrError> {
    check_ref_part(base)?;
    let tracking = format!("refs/remotes/origin/{base}");
    let scratch = crate::token_git::Scratch::new(url, Some(dir))?;
    // What the clone has already, so only the difference travels.
    for have in [tracking.as_str(), "HEAD"] {
        if let Ok(sha) = crate::token_git::resolve_in(dir, have).await {
            scratch.seed(
                if have == "HEAD" {
                    "refs/heads/have"
                } else {
                    &tracking
                },
                &sha,
            );
        }
    }
    scratch
        .fetch(&format!("+refs/heads/{base}:{tracking}"), credentials)
        .await?;
    let head = scratch.resolve(&tracking).await?;
    let mut update = crate::token_git::local_command(dir);
    update.args(["update-ref", &tracking, &head]);
    crate::token_git::local_output(update).await?;
    Ok(head)
}

/// A branch name part git and the scratch refs accept (`dev`, `release/1.2`).
fn check_ref_part(name: &str) -> Result<(), WorkerPrError> {
    let valid = !name.is_empty()
        && !name.starts_with(['-', '/'])
        && !name.ends_with('/')
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'));
    if valid {
        Ok(())
    } else {
        Err(WorkerPrError::Invalid(format!(
            "`{name}` is not a usable branch name"
        )))
    }
}

/// Turns git's "could not authenticate" output into a reason a human can act on; other output
/// passes unchanged. With `GIT_TERMINAL_PROMPT=0` a rejected or missing token ends here instead of
/// hanging on a prompt.
#[must_use]
pub fn explain_git_failure(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    // git could not start Gitoodo's sign-in helper: not a login problem, and the follow-up line
    // "terminal prompts disabled" must not make it look like one.
    if lower.contains("cannot exec") {
        return format!(
            "git could not start the Gitoodo sign-in helper; reinstall or update Gitoodo. git said: {}",
            text.lines().next().unwrap_or_default()
        );
    }
    let auth = [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "invalid username or password",
        "returned error: 401",
        "returned error: 403",
        "http basic: access denied",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    if auth {
        format!(
            "the connected account was refused (token missing, expired or without access to the \
             repository); reconnect the account in Gitoodo. git said: {}",
            text.lines().next().unwrap_or_default()
        )
    } else {
        text.to_owned()
    }
}

/// Arguments of a rewriting push (#383): like [`push_args`], but the remote branch is replaced
/// only while it still points at `expected` (`--force-with-lease` with the expected SHA), so a
/// push of somebody else in between is never overwritten.
#[must_use]
pub fn lease_push_args(url: &str, branch: &str, expected: &str) -> Vec<String> {
    let mut args = push_args(url, branch);
    // After the leading `-c` options and `push`.
    args.insert(
        5,
        format!("--force-with-lease=refs/heads/{branch}:{expected}"),
    );
    args
}

/// Pushes `HEAD` of the worktree `dir` to `branch` of `url`. `askpass` is the program git starts
/// for the credentials (the `gitoodo` binary); it must be a plain path. The push runs in a
/// scratch git directory ([`crate::token_git`]): no hook, fsmonitor or configuration of `dir`
/// takes part.
///
/// # Errors
/// `Git` with git's output (the token removed) when the push fails.
pub async fn push_branch(
    dir: &Path,
    url: &str,
    branch: &str,
    user: &str,
    token: &Token,
    askpass: &Path,
) -> Result<String, WorkerPrError> {
    push_ref(dir, url, "HEAD", branch, None, (user, token, askpass)).await
}

/// Push the assigned branch ref, never a possibly switched HEAD.
///
/// # Errors
/// As [`push_branch`].
pub async fn push_assigned_branch(
    dir: &Path,
    url: &str,
    branch: &str,
    user: &str,
    token: &Token,
    askpass: &Path,
) -> Result<String, WorkerPrError> {
    let local = format!("refs/heads/{branch}");
    push_ref(dir, url, &local, branch, None, (user, token, askpass)).await
}

/// Like [`push_branch`] for a branch the orchestrator rewrote: replaces the remote branch only if
/// it still is at `expected`.
///
/// # Errors
/// `Git` when the lease no longer holds or the push fails.
pub async fn push_branch_leased(
    dir: &Path,
    url: &str,
    branch: &str,
    expected: &str,
    credentials: (&str, &Token, &Path),
) -> Result<String, WorkerPrError> {
    push_ref(dir, url, "HEAD", branch, Some(expected), credentials).await
}

/// The head of `refs/heads/<branch>` at `url`, asked with the account; `None` when the branch is
/// not there.
///
/// # Errors
/// `Invalid` for a bad branch name, `Git` when the forge cannot be asked.
pub async fn forge_branch_head(
    url: &str,
    branch: &str,
    credentials: (&str, &Token, &Path),
) -> Result<Option<String>, WorkerPrError> {
    check_ref_part(branch)?;
    let scratch = crate::token_git::Scratch::new(url, None)?;
    let wanted = format!("refs/heads/{branch}");
    let args = vec![
        "ls-remote".to_owned(),
        "--heads".to_owned(),
        url.to_owned(),
        wanted.clone(),
    ];
    let listed = crate::token_git::run(scratch.command(&args, credentials)?, credentials.1).await?;
    Ok(listed
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(_, name)| name.trim() == wanted)
        .map(|(sha, _)| sha.trim().to_owned()))
}

/// Whether a delivery that does not contain the forge's branch may replace it with a leased push
/// (#1565): the forge head matches the worker's last fetch, and the delivery both contains the
/// current base head and preserves the forge's changes.
///
/// The push then carries `forge` as its lease, so a push in between still refuses it.
pub async fn may_replace_rebased(
    dir: &Path,
    delivered: &str,
    forge: &str,
    known: Option<&str>,
    base_head: &str,
) -> bool {
    if known.is_none_or(|known| known.trim() != forge) {
        return false;
    }
    let mut command = crate::token_git::local_command(dir);
    command.args(["merge-base", "--is-ancestor", base_head, delivered]);
    crate::token_git::local_output(command).await.is_ok()
        && keeps_forge_changes(dir, delivered, forge, base_head).await
}

/// Compare the delivery with the forge branch replayed onto the delivery's base. Use the
/// base-branch history for both sides, so a worker commit shared by both branches is still
/// checked. Track every path the forge touched before or after replay, including edits that
/// cancel each other. On overlapping paths with a net change, check the file contents
/// and the effects of individual patches that are still present in the replayed branch.
pub async fn keeps_forge_changes(
    dir: &Path,
    delivered: &str,
    forge: &str,
    base_head: &str,
) -> bool {
    let compare = async {
        let delivered = crate::token_git::resolve_in(dir, delivered).await.ok()?;
        let scratch = crate::token_git::Scratch::new("file:///", Some(dir)).ok()?;
        let output = |args: &[&str]| {
            let mut command = comparison_git(&scratch);
            command.args(args);
            crate::token_git::local_output(command)
        };
        let forge_base = output(&["merge-base", forge, base_head]).await.ok()?;
        let delivered_base = output(&["merge-base", &delivered, base_head]).await.ok()?;
        let merges = output(&[
            "rev-list",
            "--max-count=1",
            "--merges",
            &format!("{forge_base}..{forge}"),
        ])
        .await
        .ok()?;
        if !merges.is_empty() {
            return Some(false);
        }

        let expected = if forge_base == delivered_base {
            forge.to_owned()
        } else {
            output(&["merge-base", "--is-ancestor", &forge_base, &delivered_base])
                .await
                .ok()?;
            let expected = rebase_for_comparison(&scratch, forge, &delivered_base).await?;
            if !keeps_skipped_patches(&scratch, forge, &delivered_base, &expected).await? {
                return Some(false);
            }
            expected
        };
        let differences = comparison_diff(&scratch, &expected, &delivered).await?;
        if differences.is_empty() {
            return Some(true);
        }
        let replay = comparison_diff(&scratch, &delivered_base, &expected).await?;
        let replayed_paths = changed_files(&replay)?;
        let changed = changed_files(&differences)?;
        let overlaps = changed.keys().any(|path| replayed_paths.contains_key(path));
        if overlaps {
            // A net file diff can hide a revert followed by other edits in the same file.
            // Keep the replayed patches as well when accepting further work on that file.
            let missing = output(&[
                "rev-list",
                "--right-only",
                "--cherry-pick",
                &format!("{delivered}...{expected}"),
            ])
            .await
            .ok()?;
            if !missing.is_empty() {
                return Some(false);
            }
        }
        let original_paths = touched_paths(&scratch, &forge_base, forge).await?;
        let replay_history = touched_paths(&scratch, &delivered_base, &expected).await?;
        let touched: std::collections::BTreeSet<_> = original_paths
            .split_inclusive(|byte| *byte == 0)
            .chain(replay_history.split_inclusive(|byte| *byte == 0))
            .collect();
        for (path, actual) in &changed {
            if let Some(replayed) = replayed_paths.get(path) {
                if !keeps_path(&scratch, *replayed, actual.after).await? {
                    return Some(false);
                }
            } else if touched.contains(path) {
                // A revert may have left no net change. The final state of that path still counts.
                return Some(false);
            }
        }
        if overlaps {
            let commits = output(&["rev-list", &format!("{delivered_base}..{expected}")])
                .await
                .ok()?;
            // A slice, not the lines iterator: a generic iterator of borrowed lines held across
            // the awaits makes the future's `Send` depend on a higher-ranked lifetime, which the
            // compiler cannot prove where the dispatcher spawns it.
            let commits: Vec<&str> = commits.lines().collect();
            return keeps_effective_patches(&scratch, &commits, &changed).await;
        }
        Some(true)
    };
    compare.await.unwrap_or(false)
}

fn comparison_git(scratch: &crate::token_git::Scratch) -> std::process::Command {
    let mut command = scratch.local();
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    command
}

/// Replay in a disposable worktree with its own HEAD and index. Git skips patches already
/// applied to the base, including when the base changed their files again afterward.
async fn rebase_for_comparison(
    scratch: &crate::token_git::Scratch,
    forge: &str,
    onto: &str,
) -> Option<String> {
    let worktree = scratch.path().join("checkout");
    std::fs::create_dir(&worktree).ok()?;
    let run = |args: &[&str]| {
        let mut command = comparison_git(scratch);
        command
            .current_dir(&worktree)
            .env("GIT_WORK_TREE", &worktree)
            .args([
                "-c",
                "core.bare=false",
                "-c",
                "user.name=Gitoodo",
                "-c",
                "user.email=gitoodo@localhost",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args);
        crate::token_git::local_output(command)
    };
    run(&["checkout", "--detach", "--quiet", forge])
        .await
        .ok()?;
    run(&["rebase", "--no-fork-point", "--quiet", onto])
        .await
        .ok()?;
    run(&["rev-parse", "HEAD"]).await.ok()
}

async fn touched_paths(
    scratch: &crate::token_git::Scratch,
    from: &str,
    to: &str,
) -> Option<Vec<u8>> {
    comparison_bytes(
        scratch,
        &[
            "log",
            "--format=",
            "--name-only",
            "--no-renames",
            "--ignore-submodules=none",
            "-z",
            &format!("{from}..{to}"),
            "--",
        ],
    )
    .await
}

/// Diff entries consist of a metadata record followed by an unquoted, NUL-terminated path.
fn diff_entries(diff: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut records = diff.split_inclusive(|byte| *byte == 0);
    std::iter::from_fn(move || Some((records.next()?, records.next()?)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileVersion<'a> {
    mode: &'a str,
    blob: &'a str,
}

#[derive(Clone, Copy)]
struct FileChange<'a> {
    before: FileVersion<'a>,
    after: FileVersion<'a>,
}

impl<'a> FileChange<'a> {
    fn parse(entry: &'a [u8]) -> Option<Self> {
        let header = std::str::from_utf8(entry.strip_suffix(&[0])?).ok()?;
        let mut fields = header.strip_prefix(':')?.split_ascii_whitespace();
        let (old_mode, new_mode) = (fields.next()?, fields.next()?);
        Some(Self {
            before: FileVersion {
                mode: old_mode,
                blob: fields.next()?,
            },
            after: FileVersion {
                mode: new_mode,
                blob: fields.next()?,
            },
        })
    }
}

fn changed_files(diff: &[u8]) -> Option<std::collections::BTreeMap<&[u8], FileChange<'_>>> {
    diff_entries(diff)
        .map(|(entry, path)| Some((path, FileChange::parse(entry)?)))
        .collect()
}

/// Check overlapping content against the actual base file. For a newly added regular file,
/// accept extra text when the delivery retains the original contents in order.
async fn keeps_path(
    scratch: &crate::token_git::Scratch,
    expected: FileChange<'_>,
    delivered: FileVersion<'_>,
) -> Option<bool> {
    if expected.after == delivered {
        return Some(true);
    }
    if expected.after.mode != delivered.mode || !matches!(expected.after.mode, "100644" | "100755")
    {
        return Some(false);
    }
    let original = comparison_blob(scratch, expected.after.blob).await?;
    let actual = comparison_blob(scratch, delivered.blob).await?;
    if expected.before.mode == "000000" {
        return Some(keeps_added_text(&original, &actual));
    }
    if !matches!(expected.before.mode, "100644" | "100755") {
        return Some(false);
    }
    let base = comparison_blob(scratch, expected.before.blob).await?;
    let paths = ["compare-delivered", "compare-base", "compare-forge"]
        .map(|name| scratch.path().join(name));
    for (path, bytes) in paths.iter().zip([actual.as_slice(), &base, &original]) {
        std::fs::write(path, bytes).ok()?;
    }
    let mut merge = comparison_git(scratch);
    merge.args(["merge-file", "--stdout", "--"]).args(paths);
    let output = Command::from(merge)
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    match output.status.code()? {
        0 => Some(output.stdout == actual),
        1..=127 => Some(false), // Git merge-file reports the conflict count as the exit code.
        _ => None,
    }
}

/// Exact blob IDs can be compared at any size. Cap file contents before loading them for a
/// merge or a text comparison. An inconclusive comparison requires explicit approval.
async fn comparison_blob(scratch: &crate::token_git::Scratch, blob: &str) -> Option<Vec<u8>> {
    const MAX_BLOB_BYTES: u64 = 4 * 1024 * 1024;
    let size = comparison_bytes(scratch, &["cat-file", "-s", blob]).await?;
    if std::str::from_utf8(&size)
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?
        > MAX_BLOB_BYTES
    {
        return None;
    }
    comparison_bytes(scratch, &["cat-file", "blob", blob]).await
}

fn keeps_added_text(before: &[u8], after: &[u8]) -> bool {
    if before.contains(&0) || after.contains(&0) {
        return false;
    }
    // Completing a file's final line with a line break also preserves that line.
    if after
        .strip_prefix(before)
        .is_some_and(|tail| tail.starts_with(b"\n") || tail.starts_with(b"\r\n"))
    {
        return true;
    }
    let mut lines = after.split_inclusive(|byte| *byte == b'\n');
    before
        .split_inclusive(|byte| *byte == b'\n')
        .all(|line| lines.any(|candidate| candidate == line))
}

/// Rebase skips patch-equivalent commits by history, even if the base later undid a change.
/// Check the effects of the skipped commits against the content of the original forge tip.
async fn keeps_skipped_patches(
    scratch: &crate::token_git::Scratch,
    forge: &str,
    onto: &str,
    expected: &str,
) -> Option<bool> {
    let mut command = comparison_git(scratch);
    command.args([
        "rev-list",
        "--right-only",
        "--cherry-mark",
        &format!("{onto}...{forge}"),
    ]);
    let marked = crate::token_git::local_output(command).await.ok()?;
    let skipped: Vec<&str> = marked
        .lines()
        .filter_map(|line| line.strip_prefix('='))
        .collect();
    if skipped.is_empty() {
        return Some(true);
    }
    let diff = comparison_diff(scratch, forge, expected).await?;
    keeps_effective_patches(scratch, &skipped, &changed_files(&diff)?).await
}

/// Use each commit's parent as the comparison base. A change still present at the source tip
/// must stay present at the candidate tip, even if it canceled an earlier part of the diff.
async fn keeps_effective_patches(
    scratch: &crate::token_git::Scratch,
    commits: &[&str],
    changed: &std::collections::BTreeMap<&[u8], FileChange<'_>>,
) -> Option<bool> {
    if changed.is_empty() {
        return Some(true);
    }
    for commit in commits {
        let diff = comparison_diff(scratch, &format!("{commit}^"), commit).await?;
        for (entry, path) in diff_entries(&diff) {
            if let Some(tips) = changed.get(path) {
                let patch = FileChange::parse(entry)?;
                if keeps_path(scratch, patch, tips.before).await?
                    && !keeps_path(scratch, patch, tips.after).await?
                {
                    return Some(false);
                }
            }
        }
    }
    Some(true)
}

async fn comparison_diff(
    scratch: &crate::token_git::Scratch,
    from: &str,
    to: &str,
) -> Option<Vec<u8>> {
    comparison_bytes(
        scratch,
        &[
            "diff-tree",
            "-r",
            "--raw",
            "--no-commit-id",
            "--no-abbrev",
            "--no-renames",
            "--ignore-submodules=none",
            "-z",
            from,
            to,
            "--",
        ],
    )
    .await
}

async fn comparison_bytes(scratch: &crate::token_git::Scratch, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = comparison_git(scratch);
    command.args(args);
    let output = Command::from(command)
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    output.status.success().then_some(output.stdout)
}

/// What `gitoodo worker pr --replace` brings to a delivery (#1644).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplaceRequest {
    /// No `--replace`: only a content-preserving rewrite may replace the forge's branch.
    NotAsked,
    /// `--replace`, but no person approved it on the issue
    /// ([`crate::branch_replace::approval`]).
    Unapproved,
    /// `--replace`, approved by a person for the commits the approval names.
    Approved(crate::branch_replace::Approval),
}

/// How a delivery whose branch does not contain the forge's branch goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replacement {
    /// Replace the forge's branch, only while it still is at this head (`--force-with-lease`).
    Lease(String),
    /// Refused: the forge has commits the delivery lacks and nothing allows dropping them.
    Refused,
    /// `--replace` without a person's approval: refused with how to ask for it.
    Unapproved,
    /// Approved, but the forge's head is no longer the one the worker last saw (`known`):
    /// somebody pushed since, and their commits were never part of the approval.
    Moved,
    /// Approved, but the approval does not name the forge's head (this short id): the forge
    /// changed after the person answered, or the question named no commit.
    NotNamed(String),
}

/// A divergent delivery may replace the last fetched forge head under a lease. An ordinary
/// delivery must preserve the forge's changes and contain the current base (#1565), unless
/// `replace_rebased` allows an earlier base (#2044). An explicit request needs an approval naming
/// the forge head. Git refuses the lease if another push changes that head.
pub async fn replacement(
    dir: &Path,
    delivered: &str,
    (forge, known): (&str, Option<&str>),
    base_head: &str,
    request: &ReplaceRequest,
    replace_rebased: bool,
) -> Replacement {
    let last_fetched = known.is_some_and(|head| head.trim() == forge);
    match request {
        ReplaceRequest::NotAsked if replace_rebased => {
            if last_fetched && keeps_forge_changes(dir, delivered, forge, base_head).await {
                Replacement::Lease(forge.to_owned())
            } else {
                Replacement::Refused
            }
        }
        ReplaceRequest::NotAsked
            if may_replace_rebased(dir, delivered, forge, known, base_head).await =>
        {
            Replacement::Lease(forge.to_owned())
        }
        ReplaceRequest::NotAsked => Replacement::Refused,
        ReplaceRequest::Unapproved => Replacement::Unapproved,
        ReplaceRequest::Approved(approval) if !approval.names(forge) => {
            Replacement::NotNamed(forge.chars().take(12).collect())
        }
        ReplaceRequest::Approved(_) if last_fetched => Replacement::Lease(forge.to_owned()),
        ReplaceRequest::Approved(_) => Replacement::Moved,
    }
}

/// How a worker gets the approval to replace `branch` on the forge: the question it asks and
/// the command it runs after the answer. Never a git command for the person.
#[must_use]
pub fn replace_hint() -> String {
    format!(
        "if those commits are to go, ask the person with `gitoodo ask` and the id `{id}` (a \
         later ask `{id}-2`): question 1 a yes/no question whether the worker may replace the \
         branch on the forge (a choice never counts as an approval); name the forge's head \
         commit id (at least 7 characters) in question 1, since the approval covers only that \
         state; once the answer approves it, run \
         `gitoodo worker pr --replace`. Never ask the person to run git commands",
        id = crate::branch_replace::APPROVAL_ID
    )
}

/// The refusal of `--replace` without a person's approval (#1644).
#[must_use]
pub fn unapproved_text(branch: &str) -> String {
    format!(
        "nothing was pushed: replacing {branch} on the forge needs a person's approval on the \
         issue, and none was found; {}",
        replace_hint()
    )
}

/// The refusal of an approved `--replace` once the forge's branch moved on (#1644).
#[must_use]
pub fn moved_text(branch: &str) -> String {
    format!(
        "nothing was pushed: {branch} on the forge changed after you last fetched it, so the \
         approved replace would drop commits nobody approved; Gitoodo never overwrites them"
    )
}

/// The refusal of an approved `--replace` whose approval does not name the forge's head `head`
/// (#1644).
#[must_use]
pub fn not_named_text(branch: &str, head: &str) -> String {
    format!(
        "nothing was pushed: the approval to replace {branch} does not name the forge's head \
         {head}, so it does not cover the commits there now (the forge changed after the answer, \
         or the question named no commit); {}",
        replace_hint()
    )
}

/// Pushes the commit `local` names in `dir` (resolved there without token) to the branch `remote`
/// of `url` from a scratch git directory; with `lease` only while the remote branch is there.
///
/// # Errors
/// `Invalid` for a bad branch name, `Git` when `local` names no commit or the push fails.
pub async fn push_ref(
    dir: &Path,
    url: &str,
    local: &str,
    remote: &str,
    lease: Option<&str>,
    credentials: (&str, &Token, &Path),
) -> Result<String, WorkerPrError> {
    check_ref_part(remote)?;
    let sha = crate::token_git::resolve_in(dir, local).await?;
    let scratch = crate::token_git::Scratch::new(url, Some(dir))?;
    scratch
        .push(&sha, &format!("refs/heads/{remote}"), lease, credentials)
        .await
}

/// Drops the leading `-c credential.helper= -c core.askPass=` pair that the argument builders put
/// in front, so git uses the host's own credentials (satellites, #391).
#[must_use]
pub fn without_overrides(args: Vec<String>) -> Vec<String> {
    let leading = ["-c", "credential.helper=", "-c", "core.askPass="];
    if args.iter().take(4).map(String::as_str).eq(leading) {
        args.into_iter().skip(4).collect()
    } else {
        args
    }
}

/// Turns a failed login of the host's own git credentials into a reason a human can act on.
#[must_use]
pub fn explain_host_git_failure(text: &str) -> String {
    let explained = explain_git_failure(text);
    if explained == text {
        return explained;
    }
    format!(
        "this host has no usable git credential for the remote (helper, ssh key or token \
         missing, expired or without push access); set one up here. git said: {}",
        text.lines().next().unwrap_or_default()
    )
}

/// Runs git in `dir` with the host's own credentials and no prompt (a satellite holds no token).
///
/// # Errors
/// `Git` with git's output when git fails (a login problem explained).
pub async fn run_git_host(dir: &Path, args: &[String]) -> Result<String, WorkerPrError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        // git's English texts whatever the user's language: `explain_host_git_failure` reads them.
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| WorkerPrError::Git(format!("cannot run git: {e}")))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.status.success() {
        Ok(text.trim().to_owned())
    } else {
        Err(WorkerPrError::Git(explain_host_git_failure(text.trim())))
    }
}

/// Refuses a delivery while the worktree `dir` holds changes that are not committed: edits to
/// tracked files, staged changes or new files git does not ignore. The pull request would
/// otherwise carry none of them, be closed as empty and close the issue as if done (#2634).
///
/// # Errors
/// `Uncommitted` naming the files (at most [`UNCOMMITTED_SHOWN`]); `Git` when git cannot report
/// the state.
pub async fn ensure_committed(dir: &Path) -> Result<(), WorkerPrError> {
    let args: Vec<String> = ["status", "--porcelain", "--untracked-files=normal"]
        .map(String::from)
        .into();
    let status = run_git_host(dir, &args).await?;
    let lines: Vec<&str> = status
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return Ok(());
    }
    let paths: Vec<String> = lines
        .iter()
        .take(UNCOMMITTED_SHOWN)
        .map(|l| (*l).to_owned())
        .collect();
    let more = lines.len() - paths.len();
    Err(WorkerPrError::Uncommitted { paths, more })
}

/// The `GIT_ASKPASS` value for the helper at `path`: the plain path. Git starts the helper
/// directly with the prompt as its only argument, without a shell, so the path must not be
/// quoted; quotes would become part of the file name (`cannot exec ''/Users/.../Application
/// Support/...''`), which broke every clone and push from the installed app.
///
/// # Errors
/// `Invalid` for an empty path or one with a line break, which git cannot start.
pub fn askpass_command(path: &Path) -> Result<String, WorkerPrError> {
    let text = path.to_string_lossy().into_owned();
    if text.is_empty() || text.contains(['\n', '\r']) {
        return Err(WorkerPrError::Invalid(
            "the gitoodo binary path is empty or contains a line break; git cannot start it as \
             askpass helper"
                .into(),
        ));
    }
    Ok(text)
}

/// Description of the pull request: the worker's text, then the closing line.
#[must_use]
pub fn pull_body(issue: u64, extra: &str) -> String {
    let extra = extra.trim();
    if extra.is_empty() {
        format!("Closes #{issue}")
    } else {
        format!("{extra}\n\nCloses #{issue}")
    }
}

/// Opens the pull request `head` into `base` that closes `number`.
///
/// # Errors
/// `Invalid` for a bad branch or an empty title; the forge's refusal (for example when the pull
/// request already exists) as `Forge`.
pub async fn open_pr(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    head: &str,
    (base, protected): (&str, &[String]),
    title: &str,
    body: &str,
) -> Result<Issue, WorkerPrError> {
    check_protected(
        head,
        std::iter::once(base).chain(protected.iter().map(String::as_str)),
    )?;
    let title = title.trim();
    if title.is_empty() {
        return Err(WorkerPrError::Invalid("the title is empty".into()));
    }
    let new = NewPull {
        title: title.to_owned(),
        body: pull_body(number, body),
        head: head.to_owned(),
        base: base.to_owned(),
    };
    Ok(adapter.open_pull(repo, &new).await?)
}

/// What [`open_or_reuse_pr`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedPull {
    pub pull: Issue,
    /// The pull request was already open for this branch (a second `worker pr` after a push, or
    /// one an earlier run opened); the push updated it and it was adopted as the delivery, nothing
    /// new was opened.
    pub existing: bool,
    /// What adopting it changed on it (`title`, `description`, `closing line`); empty when
    /// nothing had to change.
    pub adopted: Vec<&'static str>,
}

/// The text of the pull request a worker delivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PullText<'a> {
    pub title: &'a str,
    /// The worker named the title itself (`--title`); a title made from the issue's never
    /// replaces the one of a pull request that is open already.
    pub title_given: bool,
    /// The worker's description (`--body`); empty keeps the description of an open one.
    pub body: &'a str,
    /// The section with the checks of the promises the branch touches (#2349,
    /// [`crate::promises::pr_section`]); it replaces the one an open pull request has. Empty
    /// leaves the description as the rest says.
    pub promises: &'a str,
}

/// [`open_pr`], but a pull request that is already open from `head` counts as success: a worker
/// that pushes again and repeats `worker pr`, or a later run on the same branch, gets that pull
/// request back as its delivery instead of the forge's refusal. Adopting it brings its title and
/// description up to date where the worker gave new ones and adds the closing line for `number`
/// when it lacks one, so it is linked to the issue.
///
/// # Errors
/// As [`open_pr`] when the forge refuses and no pull request from `head` is open; a forge error of
/// updating the adopted one when it had to be linked to the issue.
pub async fn open_or_reuse_pr(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    head: &str,
    branches: (&str, &[String]),
    text: PullText<'_>,
) -> Result<OpenedPull, WorkerPrError> {
    let body = if text.promises.is_empty() {
        text.body.to_owned()
    } else {
        crate::promises::with_section(text.body, text.promises)
    };
    match open_pr(adapter, repo, number, head, branches, text.title, &body).await {
        Ok(pull) => Ok(OpenedPull {
            pull,
            existing: false,
            adopted: Vec::new(),
        }),
        Err(WorkerPrError::Forge(ForgeError::Rejected { status, message }))
            if matches!(status, 409 | 422) =>
        {
            let Some(found) = existing_pull(adapter, repo, number, head).await else {
                return Err(WorkerPrError::Forge(ForgeError::Rejected {
                    status,
                    message,
                }));
            };
            adopt(adapter, repo, number, &found, text).await
        }
        Err(e) => Err(e),
    }
}

/// The open pull request from `head`: the one the forge lists with that head branch. A forge that
/// does not name the head branches of its pull requests falls back to the one open pull request
/// that closes `number`, when `head` is among the open heads.
async fn existing_pull(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    head: &str,
) -> Option<PullStatus> {
    let pulls = adapter.open_pulls(repo).await.ok()?;
    if let Some(found) = pull_from_branch(&pulls, head) {
        return Some(found.clone());
    }
    if pulls.iter().any(|p| !p.head_branch.is_empty()) {
        // The forge names the heads, and none is `head`.
        return None;
    }
    let heads = adapter.open_pull_heads(repo).await.ok()?;
    if !heads.iter().any(|h| h == head) {
        return None;
    }
    let mut linked = pulls.iter().filter(|p| p.linked_issues.contains(&number));
    let candidate = linked.next()?;
    if linked.next().is_some() {
        // Several open pull requests close the issue: not provably the one from `head`.
        return None;
    }
    Some(candidate.clone())
}

/// The open pull request of `pulls` whose head branch is `head`; `None` for none or several.
#[must_use]
pub fn pull_from_branch<'a>(pulls: &'a [PullStatus], head: &str) -> Option<&'a PullStatus> {
    let mut from = pulls
        .iter()
        .filter(|p| !head.is_empty() && p.head_branch == head);
    let found = from.next()?;
    from.next().is_none().then_some(found)
}

/// The delivery of issue `number` among the open `pulls`: the one from the run's `branch` first,
/// else the first that closes the issue. Another, older pull request that also closes the issue
/// (a person's, or one from an earlier branch) never stands in for the branch the worker pushed.
#[must_use]
pub fn delivered_pull<'a>(
    pulls: &'a [PullStatus],
    number: u64,
    branch: &str,
) -> Option<&'a PullStatus> {
    pull_from_branch(pulls, branch)
        .or_else(|| pulls.iter().find(|p| p.linked_issues.contains(&number)))
}

/// The open pull request assigned to this worker, on a branch of this repository.
#[must_use]
pub fn assigned_pull<'a>(
    pulls: &'a [PullStatus],
    number: u64,
    branch: &str,
) -> Option<&'a PullStatus> {
    pulls
        .iter()
        .find(|p| p.number == number && !p.fork && !branch.is_empty() && p.head_branch == branch)
}

/// The delivery of `work` among the open `pulls`: issues match by branch or closing link
/// ([`delivered_pull`]), while a pull-request work item (`!N`) matches only that pull request
/// on its assigned branch after this run confirmed delivery.
#[must_use]
pub fn delivered_pull_for<'a>(
    pulls: &'a [PullStatus],
    work: crate::work_key::WorkItem,
    branch: &str,
    confirmed: bool,
) -> Option<&'a PullStatus> {
    match work {
        crate::work_key::WorkItem::Issue(number) => delivered_pull(pulls, number, branch),
        crate::work_key::WorkItem::Pull(number) if confirmed => {
            assigned_pull(pulls, number, branch)
        }
        crate::work_key::WorkItem::Pull(_) => None,
    }
}

/// The changes adopting the open pull request `current` needs ([`open_or_reuse_pr`]): the
/// worker's title when it gave one, its description (with the closing line) when it gave one,
/// and the closing line for `number` when the description lacks it.
#[must_use]
pub fn adoption_edit(
    current: &Issue,
    number: u64,
    text: PullText<'_>,
) -> (IssueEdit, Vec<&'static str>) {
    let mut changed = Vec::new();
    let title = text.title.trim();
    let title =
        (text.title_given && !title.is_empty() && title != current.title.trim()).then(|| {
            changed.push("title");
            title.to_owned()
        });
    let mut wanted = if text.body.trim().is_empty() {
        current.body.clone()
    } else {
        pull_body(number, text.body)
    };
    if !text.promises.is_empty() {
        wanted = crate::promises::with_section(&wanted, text.promises);
    }
    let body = if crate::forge::pulls::closing_refs(&wanted).contains(&number) {
        (wanted != current.body).then(|| {
            changed.push("description");
            wanted
        })
    } else {
        changed.push("closing line");
        Some(pull_body(number, &wanted))
    };
    (IssueEdit { title, body }, changed)
}

/// Takes the open pull request `found` as the delivery: updates title and description where
/// [`adoption_edit`] says so. Only a failed link to the issue is an error; a title or description
/// the forge did not take leaves the delivery standing.
async fn adopt(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    found: &PullStatus,
    text: PullText<'_>,
) -> Result<OpenedPull, WorkerPrError> {
    let current = adapter
        .get_issue(repo, found.number, IssueKind::Pull)
        .await?;
    let (edit, adopted) = adoption_edit(&current, number, text);
    if adopted.is_empty() {
        return Ok(OpenedPull {
            pull: current,
            existing: true,
            adopted,
        });
    }
    let links = adopted.contains(&"closing line");
    match adapter
        .update_issue(repo, found.number, IssueKind::Pull, &edit)
        .await
    {
        Ok(pull) => Ok(OpenedPull {
            pull,
            existing: true,
            adopted,
        }),
        Err(e) if links => Err(e.into()),
        Err(_) => Ok(OpenedPull {
            pull: current,
            existing: true,
            adopted: Vec::new(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn commit(dir: &Path, file: &str) -> String {
        std::fs::write(dir.join(file), file).unwrap();
        git(dir, &["add", file]);
        git(dir, &["commit", "-qm", file]);
        git(dir, &["rev-parse", "HEAD"])
    }

    /// A worker that rebased its own branch onto the base (#1565): the forge still has the old
    /// branch `forge`. The rebased branch may replace it only while the forge's head is the one
    /// the worker last saw and the delivery contains the base's current head.
    #[tokio::test]
    async fn a_rebased_branch_replaces_only_an_unchanged_forge_head_and_holds_the_base() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "dev"]);
        commit(dir, "a");
        git(dir, &["checkout", "-qb", "gitoodo/1"]);
        let forge = commit(dir, "work");
        git(dir, &["checkout", "-q", "dev"]);
        let base = commit(dir, "b");
        git(dir, &["checkout", "-q", "gitoodo/1"]);
        git(dir, &["rebase", "-q", "dev"]);
        let rebased = git(dir, &["rev-parse", "HEAD"]);
        assert_ne!(rebased, forge);

        // Unchanged forge head, base contained: the leased replace is allowed.
        assert!(may_replace_rebased(dir, &rebased, &forge, Some(&forge), &base).await);
        // The forge moved on since the worker looked: refused.
        assert!(!may_replace_rebased(dir, &rebased, &forge, Some(&base), &base).await);
        // An older satellite that sent no head: refused.
        assert!(!may_replace_rebased(dir, &rebased, &forge, None, &base).await);
        // The delivery lacks the base's head (the old, not rebased branch): refused.
        assert!(!may_replace_rebased(dir, &forge, &forge, Some(&forge), &base).await);
        // The base moved again after the rebase: refused until it is rebased once more.
        git(dir, &["checkout", "-q", "dev"]);
        let newer = commit(dir, "c");
        assert!(!may_replace_rebased(dir, &rebased, &forge, Some(&forge), &newer).await);
    }

    /// The base moved on again after the worker's rebase (#2044): the forge keeps only the
    /// older version of the same commit. With the setting on, the leased replace goes ahead
    /// without a person's approval; off, it waits for one as before. A change the delivery lacks
    /// is never replaced unasked.
    #[tokio::test]
    async fn a_rebase_onto_a_base_that_moved_on_again_replaces_only_the_same_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        git(dir, &["init", "-q", "-b", "dev"]);
        commit(dir, "a");
        git(dir, &["checkout", "-qb", "gitoodo/1"]);
        let forge = commit(dir, "work");
        git(dir, &["checkout", "-q", "dev"]);
        commit(dir, "b");
        git(dir, &["checkout", "-q", "gitoodo/1"]);
        git(dir, &["rebase", "-q", "dev"]);
        let rebased = git(dir, &["rev-parse", "HEAD"]);
        git(dir, &["checkout", "-q", "dev"]);
        let newer = commit(dir, "c");
        let at = (forge.as_str(), Some(forge.as_str()));
        let ask = &ReplaceRequest::NotAsked;

        assert_eq!(
            replacement(dir, &rebased, at, &newer, ask, true).await,
            Replacement::Lease(forge.clone())
        );
        assert_eq!(
            replacement(dir, &rebased, at, &newer, ask, false).await,
            Replacement::Refused
        );
        // The forge moved on since the worker looked: never without a person.
        let unseen = (forge.as_str(), Some(newer.as_str()));
        assert_eq!(
            replacement(dir, &rebased, unseen, &newer, ask, true).await,
            Replacement::Refused
        );

        // A commit on the forge whose change the delivery lacks: asked, setting or not.
        git(dir, &["checkout", "-q", "-B", "theirs", &forge]);
        let theirs = commit(dir, "theirs");
        let at = (theirs.as_str(), Some(theirs.as_str()));
        assert_eq!(
            replacement(dir, &rebased, at, &newer, ask, true).await,
            Replacement::Refused
        );
        // A merge of the base into the forge's branch is no change the delivery shows: asked.
        git(dir, &["checkout", "-q", "-B", "merged", &forge]);
        git(dir, &["merge", "-q", "--no-ff", "--no-edit", "dev"]);
        let merged = git(dir, &["rev-parse", "HEAD"]);
        let at = (merged.as_str(), Some(merged.as_str()));
        assert_eq!(
            replacement(dir, &rebased, at, &newer, ask, true).await,
            Replacement::Refused
        );
    }

    #[test]
    fn branch_guard_refuses_protected_and_odd_names() {
        assert!(check_branch("gitoodo/42-login", "dev").is_ok());
        assert!(check_branch("dev", "dev").is_err());
        assert!(check_branch("main", "main").is_err());
        assert!(check_branch("main", "dev").is_ok());
        assert!(check_branch("HEAD", "dev").is_err());
        assert!(check_branch("release", "release").is_err());
        assert!(check_branch("-f", "dev").is_err());
        assert!(check_branch("a b", "dev").is_err());
        assert!(check_branch("", "dev").is_err());
    }

    #[test]
    fn remote_is_built_from_the_account_origin_only() {
        assert_eq!(
            remote_url("https://git.example/", "acme/app").unwrap(),
            "https://git.example/acme/app.git"
        );
        assert_eq!(
            remote_url("https://api.github.com", "acme/app").unwrap(),
            "https://github.com/acme/app.git"
        );
        assert!(remote_url("https://u:p@git.example", "a/b").is_err());
        assert!(remote_url("ssh://git@git.example", "a/b").is_err());
        assert!(remote_url("nonsense", "a/b").is_err());
    }

    #[test]
    fn a_helper_that_cannot_start_is_no_login_problem() {
        let said = explain_git_failure(
            "fatal: cannot exec '/x/gitoodo': No such file or directory\nfatal: could not read \
             Username for 'https://x': terminal prompts disabled",
        );
        assert!(said.starts_with("git could not start the Gitoodo sign-in helper"));
        assert!(!said.contains("account was refused"));
    }

    #[test]
    fn askpass_command_is_the_plain_path() {
        let q = |p: &str| askpass_command(Path::new(p)).unwrap();
        assert_eq!(q("/usr/local/bin/gitoodo"), "/usr/local/bin/gitoodo");
        assert_eq!(
            q("/Users/a/Library/Application Support/x.y/bin/gitoodo"),
            "/Users/a/Library/Application Support/x.y/bin/gitoodo"
        );
        assert_eq!(q("/tmp/it's here/g"), "/tmp/it's here/g");
        assert!(askpass_command(Path::new("/tmp/a\nb")).is_err());
        assert!(askpass_command(Path::new("")).is_err());
    }

    /// Real git against a server that asks for a login: git must start the helper from a folder
    /// with a space and a quote in its name (as `Application Support`) and pass the prompt.
    #[cfg(unix)]
    #[tokio::test]
    async fn real_git_starts_an_askpass_helper_in_a_path_with_spaces() {
        use std::io::{Read, Write};
        use std::os::unix::fs::PermissionsExt;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(4) {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\
                      Content-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let dir = std::env::temp_dir().join(format!("gitoodo ask'pass {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("helper");
        let log = dir.join("log");
        std::fs::write(
            &helper,
            format!(
                "#!/bin/sh\necho \"$1\" >> '{}'\necho x\n",
                log.display().to_string().replace('\'', "'\\''")
            ),
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = Command::new("git")
            .args(["-c", "credential.helper=", "ls-remote"])
            .arg(format!("http://127.0.0.1:{port}/r"))
            .env("GIT_ASKPASS", askpass_command(&helper).unwrap())
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .await
            .unwrap();
        let asked = std::fs::read_to_string(&log).unwrap_or_default();
        std::fs::remove_dir_all(&dir).ok();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(
            !said.contains("cannot exec"),
            "git could not start the helper: {said}"
        );
        assert!(
            asked.contains("Username for"),
            "helper not asked; git said: {said}"
        );
    }

    #[test]
    fn askpass_answers_user_and_token_and_nothing_else() {
        let a = |p| askpass_answer(p, "bot", "tok", "x");
        assert_eq!(a("Username for 'https://x': "), Some("bot".into()));
        assert_eq!(a("Password for 'https://bot@x': "), Some("tok".into()));
        assert_eq!(a("Password for 'https://bot@X': "), Some("tok".into()));
        assert_eq!(a("Enter passphrase for key"), None);
        // Another host, a port the forge does not use, no address, no expected host: nothing.
        assert_eq!(a("Password for 'https://bot@evil.example': "), None);
        assert_eq!(a("Password for 'https://bot@x.evil.example': "), None);
        assert_eq!(a("Password for 'https://bot@x:8443': "), None);
        assert_eq!(a("Password: "), None);
        assert_eq!(
            askpass_answer("Password for 'https://x': ", "bot", "tok", ""),
            None
        );
        assert_eq!(push_username(ForgeKind::GitHub, "me"), "x-access-token");
        assert_eq!(push_username(ForgeKind::GitLab, "me"), "oauth2");
        assert_eq!(push_username(ForgeKind::Gitea, "me"), "me");
    }

    #[test]
    fn push_never_carries_the_token_in_arguments() {
        let args = push_args("https://git.example/a/b.git", "gitoodo/1-x");
        assert!(args.iter().all(|a| !a.contains("tok")));
        assert!(args.contains(&"credential.helper=".to_owned()));
        assert!(!args.iter().any(|a| a == "--force" || a == "-f"));
        assert_eq!(args.last().unwrap(), "HEAD:refs/heads/gitoodo/1-x");
    }

    #[test]
    fn fetch_never_carries_the_token_in_arguments() {
        let args = fetch_base_args("https://git.example/a/b.git", "dev");
        assert!(args.iter().all(|a| !a.contains("tok")));
        assert!(args.contains(&"credential.helper=".to_owned()));
        assert_eq!(
            args.last().unwrap(),
            "+refs/heads/dev:refs/remotes/origin/dev"
        );
    }

    #[test]
    fn auth_failures_become_a_readable_reason() {
        let said =
            explain_git_failure("fatal: Authentication failed for 'https://git.example/a/b.git/'");
        assert!(said.contains("reconnect the account"), "{said}");
        assert!(said.contains("Authentication failed"));
        let prompt = explain_git_failure(
            "fatal: could not read Username for 'https://x': terminal prompts disabled",
        );
        assert!(prompt.contains("reconnect the account"));
        assert_eq!(
            explain_git_failure("fatal: not a repo"),
            "fatal: not a repo"
        );
    }

    #[test]
    fn body_always_closes_the_issue() {
        assert_eq!(pull_body(7, ""), "Closes #7");
        assert_eq!(pull_body(7, " Did it. "), "Did it.\n\nCloses #7");
    }

    fn open_pull(number: u64, branch: &str, closes: &[u64]) -> PullStatus {
        PullStatus {
            number,
            title: String::new(),
            html_url: String::new(),
            linked_issues: closes.to_vec(),
            checks: crate::model::ChecksState::None,
            failed_checks: Vec::new(),
            mergeable: crate::model::Mergeable::Unknown,
            updated_at: None,
            author: String::new(),
            by_orchestrator: false,
            author_gone: false,
            outside_care: false,
            orphan: None,
            body: String::new(),
            labels: Vec::new(),
            head_branch: branch.into(),
            draft: false,
            fork: false,
        }
    }

    /// #1605: after a run, the delivery is the pull request from the run's branch, even when an
    /// older one from another branch closes the issue too and is listed first.
    #[test]
    fn the_delivered_pull_request_is_the_one_from_the_runs_branch() {
        let pulls = vec![
            open_pull(1339, "feat/628-search", &[628]),
            open_pull(2080, "gitoodo/628-search", &[628]),
        ];
        let found = delivered_pull(&pulls, 628, "gitoodo/628-search").map(|p| p.number);
        assert_eq!(found, Some(2080));
        // Not linked yet, still the branch's.
        let pulls = vec![
            open_pull(1339, "feat/628-search", &[628]),
            open_pull(2080, "gitoodo/628-search", &[]),
        ];
        let found = delivered_pull(&pulls, 628, "gitoodo/628-search").map(|p| p.number);
        assert_eq!(found, Some(2080));
        // No pull request from the branch: the one that closes the issue, as before.
        let found = delivered_pull(&pulls, 628, "gitoodo/628-other").map(|p| p.number);
        assert_eq!(found, Some(1339));
        assert_eq!(delivered_pull(&pulls, 9, "gitoodo/9-x"), None);
    }

    fn pull_issue(title: &str, body: &str) -> Issue {
        Issue {
            repo: "o/r".into(),
            number: 12,
            kind: IssueKind::Pull,
            title: title.into(),
            body: body.into(),
            labels: Vec::new(),
            assignees: Vec::new(),
            author: String::new(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    #[test]
    fn adopting_changes_only_what_the_worker_gave_and_always_links() {
        let current = pull_issue("feat: x (#7)", "Did it.\n\nCloses #7");
        let plain = PullText {
            title: "Issue title (#7)",
            title_given: false,
            body: "",
            promises: "",
        };
        // A title made from the issue never replaces the pull request's own.
        let (edit, changed) = adoption_edit(&current, 7, plain);
        assert!(changed.is_empty());
        assert_eq!(edit, IssueEdit::default());
        let given = PullText {
            title: "feat: y (#7)",
            title_given: true,
            body: "Did more.",
            promises: "",
        };
        let (edit, changed) = adoption_edit(&current, 7, given);
        assert_eq!(changed, vec!["title", "description"]);
        assert_eq!(edit.title.as_deref(), Some("feat: y (#7)"));
        assert_eq!(edit.body.as_deref(), Some("Did more.\n\nCloses #7"));
        // A description without the closing line gets it.
        let unlinked = pull_issue("x", "Work in progress.");
        let (edit, changed) = adoption_edit(&unlinked, 7, plain);
        assert_eq!(changed, vec!["closing line"]);
        assert_eq!(edit.body.as_deref(), Some("Work in progress.\n\nCloses #7"));
    }

    /// #2349: a delivery without a new description still brings the promise checks up to date.
    #[test]
    fn adopting_replaces_the_promises_section_and_keeps_the_rest() {
        let section = |result: &str| {
            format!("<!-- gitoodo:promises -->\n### Promises\n{result}\n<!-- /gitoodo:promises -->")
        };
        let current = pull_issue(
            "x",
            &format!("Did it.\n\nCloses #7\n\n{}", section("failed")),
        );
        let fresh = section("passed");
        let text = PullText {
            title: "x",
            title_given: false,
            body: "",
            promises: &fresh,
        };
        let (edit, changed) = adoption_edit(&current, 7, text);
        assert_eq!(changed, vec!["description"]);
        assert_eq!(
            edit.body.as_deref(),
            Some(format!("Did it.\n\nCloses #7\n\n{fresh}").as_str())
        );
    }

    #[test]
    fn delivered_pull_for_keeps_pull_and_issue_namespaces_separate() {
        use crate::work_key::WorkItem;
        let pulls = vec![
            open_pull(10, "gitoodo/7-issue", &[7]),
            open_pull(7, "person/feature", &[]),
        ];
        assert_eq!(
            delivered_pull_for(&pulls, WorkItem::Issue(7), "gitoodo/7-issue", false)
                .map(|p| p.number),
            Some(10)
        );
        assert_eq!(
            delivered_pull_for(&pulls, WorkItem::Pull(7), "gitoodo/7-issue", true),
            None
        );
        assert_eq!(
            delivered_pull_for(&pulls, WorkItem::Pull(7), "person/feature", true).map(|p| p.number),
            Some(7)
        );
        assert_eq!(
            delivered_pull_for(&pulls, WorkItem::Pull(7), "person/feature", false),
            None
        );
        assert_eq!(
            delivered_pull_for(&pulls, WorkItem::Pull(99), "gitoodo/7-issue", true),
            None
        );
    }
}
