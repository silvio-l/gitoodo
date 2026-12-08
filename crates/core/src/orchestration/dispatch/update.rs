//! Bringing a finished worker's branch up to date with its base (#383) so the merge gate can pass
//! again: rebase it (fast-forward-only, rebase) or merge the base into it (squash, merge commit),
//! then push through the credential-free askpass route. The branch is only rewritten while the
//! remote still is at the head the orchestrator read (`--force-with-lease` on that SHA).
//!
//! The worker's worktree is used while it holds exactly that head, clean. When it does not (it
//! was cleaned up, a later run left other commits in it, it has uncommitted changes), the update
//! runs in a temporary detached worktree of the repository's clone instead, from the head the
//! forge reported ([`update_branch_or_detached`]); the worker's worktree is left as it is.

use super::merge::UpdateKind;
use crate::secrets::Token;
use crate::token_git::Credentials;
use crate::worker_pr::{
    WorkerPrError, check_branch, fetch_base, lease_push_args, push_branch_leased, run_git_host,
    without_overrides,
};
use std::path::Path;
use tokio::process::Command;

/// One branch update.
#[derive(Debug, Clone, Copy)]
pub struct BranchUpdate<'a> {
    /// The worker's worktree with the branch checked out.
    pub dir: &'a Path,
    /// Explicit remote address (never stored in the git config).
    pub url: &'a str,
    pub base: &'a str,
    pub branch: &'a str,
    /// Head of the branch on the forge; the local branch must be there too and the push only
    /// replaces this value.
    pub expected_head: &'a str,
    pub kind: UpdateKind,
    /// Explicit author/committer identity `(name, email)` for merge/rebase commits (e.g. Gitoodo's
    /// write account on a person's pull request, #2377). When `None`, the worktree's own git
    /// identity is kept.
    pub identity: Option<(&'a str, &'a str)>,
}

/// What an update did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateOutcome {
    /// The branch already contains the base: nothing changed, nothing pushed.
    UpToDate,
    /// Updated and pushed; `head` is the new branch head.
    Updated { head: String },
    /// The branch and the base change the same lines; the update was undone.
    Conflict { files: Vec<String> },
}

/// How the network steps (fetch, push) of an update authenticate.
#[derive(Debug, Clone, Copy)]
pub enum Access<'a> {
    /// The connected account's keychain token through the askpass route (`user`, token, path of
    /// the `gitoodo` binary): the main host.
    Account(&'a str, &'a Token, &'a Path),
    /// The git credentials this host already has (helper, ssh key): a satellite, which holds no
    /// token (#391). `BranchUpdate::url` is then usually the remote's name (`origin`).
    HostGit,
    /// No network at all (#965): the main host has just sent the base into the copy, the update
    /// works on `origin/<base>` as it is there and leaves the push to the main host.
    Offline,
}

/// Updates `update.branch` onto the current head of `update.base` and pushes it.
///
/// # Errors
/// `Invalid` when the worktree is not the expected, clean branch checkout; `Git` when fetching,
/// updating (other than a conflict) or pushing fails, including a push that lost the lease.
pub async fn update_branch(
    update: &BranchUpdate<'_>,
    credentials: (&str, &Token, &Path),
) -> Result<UpdateOutcome, WorkerPrError> {
    let (user, token, askpass) = credentials;
    update_branch_with(update, Access::Account(user, token, askpass)).await
}

/// [`update_branch`] with an explicit way to authenticate.
///
/// # Errors
/// As [`update_branch`]; with [`Access::HostGit`] a refused or missing login is explained as the
/// host's own credential problem.
pub async fn update_branch_with(
    update: &BranchUpdate<'_>,
    access: Access<'_>,
) -> Result<UpdateOutcome, WorkerPrError> {
    check_branch(update.branch, update.base)?;
    ensure_owned_checkout(update).await?;
    // With the account, the token-carrying fetch runs in a scratch git directory, never in the
    // worker's worktree (whose hooks and configuration the worker controls).
    let base_head = match access {
        Access::Account(user, token, askpass) => {
            fetch_base(update.dir, update.url, update.base, (user, token, askpass)).await?
        }
        Access::HostGit => {
            let fetch = fetch_args(update.url, update.base);
            run_git_host(update.dir, &without_overrides(fetch)).await?;
            git(update.dir, &["rev-parse", "FETCH_HEAD^{commit}"]).await?
        }
        Access::Offline => {
            let tracking = format!("refs/remotes/origin/{}^{{commit}}", update.base);
            git(update.dir, &["rev-parse", "--verify", &tracking]).await?
        }
    };
    if git(
        update.dir,
        &["merge-base", "--is-ancestor", &base_head, "HEAD"],
    )
    .await
    .is_ok()
    {
        return Ok(UpdateOutcome::UpToDate);
    }
    if let Some(files) = integrate(update, &base_head).await? {
        return Ok(UpdateOutcome::Conflict { files });
    }
    let head = git(update.dir, &["rev-parse", "HEAD"]).await?;
    match access {
        Access::Account(user, token, askpass) => {
            push_branch_leased(
                update.dir,
                update.url,
                update.branch,
                update.expected_head,
                (user, token, askpass),
            )
            .await?;
        }
        Access::HostGit => {
            let push = lease_push_args(update.url, update.branch, update.expected_head);
            run_git_host(update.dir, &without_overrides(push)).await?;
        }
        Access::Offline => {}
    }
    Ok(UpdateOutcome::Updated { head })
}

/// Updates the pull request's branch like [`update_branch`], in the worker's worktree while it is
/// the expected clean checkout, else in a temporary detached worktree of `clone` (the repository's
/// clone the worktrees were cut from), so a missing or diverged worker worktree never keeps a
/// finished pull request from its update.
///
/// # Errors
/// As [`update_branch`]; `Git` as well when the clone cannot fetch the pull request's head or
/// that head is no longer `expected_head`.
pub async fn update_branch_or_detached(
    clone: &Path,
    update: &BranchUpdate<'_>,
    credentials: Credentials<'_>,
) -> Result<UpdateOutcome, WorkerPrError> {
    if update.dir.is_dir() && ensure_owned_checkout(update).await.is_ok() {
        match update_branch(update, credentials).await {
            // The worker's checkout cannot switch between two spellings of one file name: the
            // detached update integrates without a checkout instead.
            Err(err) if checkout_collision(&err) => {}
            other => return other,
        }
    }
    update_detached(clone, update, credentials).await
}

/// The update without the worker's worktree: base and branch are fetched into `clone` (objects
/// only, no ref of the clone besides `origin/<base>` moves), integrated in a detached worktree
/// with hooks off, pushed with the lease on `expected_head`, and the worktree removed again.
async fn update_detached(
    clone: &Path,
    update: &BranchUpdate<'_>,
    credentials: Credentials<'_>,
) -> Result<UpdateOutcome, WorkerPrError> {
    check_branch(update.branch, update.base)?;
    let base_head = fetch_base(clone, update.url, update.base, credentials).await?;
    let scratch = crate::token_git::Scratch::new(update.url, Some(clone))?;
    let tracking = "refs/heads/pull";
    scratch
        .fetch(
            &format!("+refs/heads/{}:{tracking}", update.branch),
            credentials,
        )
        .await?;
    let head = scratch.resolve(tracking).await?;
    if head != update.expected_head {
        return Err(WorkerPrError::Git(
            "the pull request's branch moved while it was being updated".into(),
        ));
    }
    if git(clone, &["merge-base", "--is-ancestor", &base_head, &head])
        .await
        .is_ok()
    {
        return Ok(UpdateOutcome::UpToDate);
    }
    let fork = git(clone, &["merge-base", &base_head, &head]).await?;
    prefetch(clone, update.url, credentials, [&head, &base_head, &fork]).await?;
    let room = crate::hygiene::temp::scratch("update")
        .map_err(|e| WorkerPrError::Git(format!("cannot create a scratch folder: {e}")))?;
    let dir = room.path().join("work");
    let dir_text = dir.to_string_lossy().into_owned();
    git(
        clone,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "worktree",
            "add",
            "--detach",
            "--quiet",
            &dir_text,
            &head,
        ],
    )
    .await?;
    let detached = BranchUpdate {
        dir: &dir,
        ..*update
    };
    let result = integrate_and_push(&detached, &base_head, credentials).await;
    // The temporary worktree goes whatever happened; a leftover entry is pruned.
    let _ = git(clone, &["worktree", "remove", "--force", &dir_text]).await;
    let _ = git(clone, &["worktree", "prune"]).await;
    result
}

/// The files that conflict between `branch` and `base` as they are on the forge now (#1575):
/// both are fetched fresh into the clone `clone` (objects only; `origin/<base>` moves, no other
/// ref of the clone), with what is missing of a partial clone, and compared there
/// ([`crate::stall_solve::conflict_sides_at`], at most `limit` files read). Works whichever
/// machine the branch was worked on, and never answers from an old copy.
///
/// # Errors
/// `Git` with a readable reason (the token removed) when a fetch fails, e.g. the branch is not
/// on the forge.
pub async fn fresh_conflicts(
    clone: &Path,
    url: &str,
    base: &str,
    branch: &str,
    credentials: Credentials<'_>,
    limit: usize,
) -> Result<Vec<crate::stall_solve::ConflictSide>, WorkerPrError> {
    check_branch(branch, base)?;
    let base_head = fetch_base(clone, url, base, credentials).await?;
    let scratch = crate::token_git::Scratch::new(url, Some(clone))?;
    let tracking = "refs/heads/conflicts";
    scratch
        .fetch(&format!("+refs/heads/{branch}:{tracking}"), credentials)
        .await?;
    let head = scratch.resolve(tracking).await?;
    let fork = git(clone, &["merge-base", &base_head, &head]).await?;
    prefetch(clone, url, credentials, [&head, &base_head, &fork]).await?;
    // The base's side of the history too: `git log` names its last change per file.
    {
        let (clone, url) = (clone.to_path_buf(), url.to_owned());
        let (user, token, askpass) = credentials;
        let (user, token, askpass) = (user.to_owned(), token.clone(), askpass.to_path_buf());
        let (base_head, since) = (base_head.clone(), format!("^{fork}"));
        tokio::task::spawn_blocking(move || {
            let login = (user.as_str(), &token, askpass.as_path());
            crate::token_git::prefetch_history(&clone, &[&base_head, &since], &url, login)
        })
        .await
        .map_err(|e| WorkerPrError::Git(format!("prefetch stopped: {e}")))??;
    }
    let clone = clone.to_path_buf();
    tokio::task::spawn_blocking(move || {
        crate::stall_solve::conflict_sides_at(&clone, &base_head, &head, limit)
    })
    .await
    .map_err(|e| WorkerPrError::Git(format!("the comparison stopped: {e}")))
}

/// The objects a detached update needs from a partial clone (#755): the whole trees of the head,
/// the base and their fork point, and the history of the branch since the fork. A complete clone
/// needs nothing and fetches nothing.
pub(crate) async fn prefetch(
    clone: &Path,
    url: &str,
    (user, token, askpass): Credentials<'_>,
    [head, base, fork]: [&str; 3],
) -> Result<(), WorkerPrError> {
    let (clone, url) = (clone.to_path_buf(), url.to_owned());
    let (user, token, askpass) = (user.to_owned(), token.clone(), askpass.to_path_buf());
    let (head, base, fork) = (head.to_owned(), base.to_owned(), fork.to_owned());
    tokio::task::spawn_blocking(move || {
        let login = (user.as_str(), &token, askpass.as_path());
        for rev in [&head, &base, &fork] {
            crate::token_git::prefetch_missing(&clone, rev, &url, login)?;
        }
        let since = format!("^{fork}");
        crate::token_git::prefetch_history(&clone, &[&head, &since], &url, login)?;
        Ok(())
    })
    .await
    .map_err(|e| WorkerPrError::Git(format!("prefetch stopped: {e}")))?
}

/// Integrates the base into the detached checkout `update.dir` and pushes its new head.
async fn integrate_and_push(
    update: &BranchUpdate<'_>,
    base_head: &str,
    credentials: Credentials<'_>,
) -> Result<UpdateOutcome, WorkerPrError> {
    if let Some(files) = integrate(update, base_head).await? {
        return Ok(UpdateOutcome::Conflict { files });
    }
    let head = git(update.dir, &["rev-parse", "HEAD"]).await?;
    push_branch_leased(
        update.dir,
        update.url,
        update.branch,
        update.expected_head,
        credentials,
    )
    .await?;
    Ok(UpdateOutcome::Updated { head })
}

fn fetch_args(url: &str, base: &str) -> Vec<String> {
    [
        "-c",
        "credential.helper=",
        "-c",
        "core.askPass=",
        "fetch",
        "--no-tags",
        url,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .chain([format!("+refs/heads/{base}")])
    .collect()
}

async fn ensure_owned_checkout(update: &BranchUpdate<'_>) -> Result<(), WorkerPrError> {
    let checked_out = git(update.dir, &["symbolic-ref", "--short", "HEAD"]).await?;
    if checked_out != update.branch {
        return Err(WorkerPrError::Invalid(format!(
            "the worktree has `{checked_out}` checked out, not `{}`",
            update.branch
        )));
    }
    if git(update.dir, &["rev-parse", "HEAD"]).await? != update.expected_head {
        return Err(WorkerPrError::Invalid(
            "the local branch differs from the pull request's head; it is not rewritten".into(),
        ));
    }
    if !git(update.dir, &["status", "--porcelain"])
        .await?
        .is_empty()
    {
        return Err(WorkerPrError::Invalid(
            "the worktree has uncommitted changes".into(),
        ));
    }
    Ok(())
}

/// Rebases or merges; `Some(files)` after a conflict (already aborted), `None` when it worked.
async fn integrate(
    update: &BranchUpdate<'_>,
    base_head: &str,
) -> Result<Option<Vec<String>>, WorkerPrError> {
    // No hook of the checkout runs while the dispatcher rebases or merges.
    let mut args: Vec<String> = vec!["-c".into(), "core.hooksPath=/dev/null".into()];
    args.extend(identity_args(update.dir, update.identity).await);
    let abort = match update.kind {
        UpdateKind::Rebase => {
            args.extend(["rebase".into(), base_head.to_owned()]);
            "rebase"
        }
        UpdateKind::MergeBase => {
            args.extend([
                "merge".into(),
                "--no-edit".into(),
                "-m".into(),
                format!("Merge {} into {}", update.base, update.branch),
                base_head.to_owned(),
            ]);
            "merge"
        }
    };
    // Plain conflict markers whatever the user's git prefers, so a changelog conflict can be
    // read back ([`union_conflicts`]).
    args.splice(
        2..2,
        ["-c".to_owned(), "merge.conflictStyle=merge".to_owned()],
    );
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut step = git_with_identity(update.dir, &refs, update.identity).await;
    // A file whose name the base changed only in case or Unicode form (`für` precomposed or not)
    // is one file on macOS and Windows: the checkout of the rebase or merge stops on it although
    // the histories do not conflict (#2624). A detached update then integrates in the object
    // store, without a checkout; the worker's own checkout is left as it was.
    if let Err(failure) = &step
        && checkout_collision(failure)
    {
        let _ = git(update.dir, &[abort, "--abort"]).await;
        if git(update.dir, &["symbolic-ref", "-q", "HEAD"])
            .await
            .is_err()
        {
            return integrate_without_checkout(update, base_head).await;
        }
        return step.map(|_| None);
    }
    // A conflict only in changelogs (both sides added entries at the same place) is no conflict
    // (#1493): both entries are kept and the update goes on, step by step of the rebase.
    for _ in 0..MAX_CHANGELOG_STEPS {
        let Err(failure) = step else {
            return Ok(None);
        };
        let listed = git(update.dir, &["diff", "--name-only", "--diff-filter=U"]).await?;
        let files: Vec<String> = listed.lines().map(str::to_owned).collect();
        if files.is_empty() || !files.iter().all(|f| is_changelog(f)) {
            // Leave the worktree as it was, whatever went wrong.
            let _ = git(update.dir, &[abort, "--abort"]).await;
            return if files.is_empty() {
                Err(failure)
            } else {
                Ok(Some(files))
            };
        }
        if !resolve_changelogs(update.dir, &files).await {
            let _ = git(update.dir, &[abort, "--abort"]).await;
            return Ok(Some(files));
        }
        // The same `-c` settings (hooks off, plain markers) for the next step.
        step = go_on(update.dir, update.kind, &args[..4], update.identity).await;
    }
    let files = git(update.dir, &["diff", "--name-only", "--diff-filter=U"]).await?;
    let _ = git(update.dir, &[abort, "--abort"]).await;
    Ok(Some(files.lines().map(str::to_owned).collect()))
}

/// A rebase or merge that stopped because the checkout would overwrite a file git does not
/// track: in a fresh worktree that is a name the file system takes for another one (case,
/// Unicode form), not a real file of somebody's.
fn checkout_collision(err: &WorkerPrError) -> bool {
    let text = err.to_string();
    text.contains("untracked working tree files would be overwritten")
        || text.contains("untracked working tree file would be overwritten")
}

/// The update without a checkout (#2624): every commit of the branch is replayed onto the base
/// with `git merge-tree` and `git commit-tree` (authors, dates and messages kept, the committer
/// as for a rebase), or the base merged in the same way, and the detached `HEAD` moved to the
/// result. Commits the base already has are left out like a rebase does. `Some(files)` when a
/// commit conflicts; nothing is changed then.
async fn integrate_without_checkout(
    update: &BranchUpdate<'_>,
    base_head: &str,
) -> Result<Option<Vec<String>>, WorkerPrError> {
    let dir = update.dir;
    let identity = identity_args(dir, update.identity).await;
    let head = git(dir, &["rev-parse", "HEAD"]).await?;
    let result = match update.kind {
        UpdateKind::Rebase => {
            let range = format!("{base_head}...{head}");
            let listed = git(
                dir,
                &[
                    "rev-list",
                    "--reverse",
                    "--no-merges",
                    "--right-only",
                    "--cherry-pick",
                    &range,
                ],
            )
            .await?;
            let mut onto = base_head.to_owned();
            for commit in listed.lines() {
                let parent = git(dir, &["rev-parse", &format!("{commit}^")]).await?;
                let tree = match merge_tree(dir, &parent, &onto, commit).await? {
                    Ok(tree) => tree,
                    Err(files) => return Ok(Some(files)),
                };
                // A commit whose change the base has already is dropped, as a rebase does.
                if tree == git(dir, &["rev-parse", &format!("{onto}^{{tree}}")]).await? {
                    continue;
                }
                onto =
                    commit_like(dir, &identity, update.identity, &tree, &[&onto], commit).await?;
            }
            onto
        }
        UpdateKind::MergeBase => {
            let fork = git(dir, &["merge-base", &head, base_head]).await?;
            let tree = match merge_tree(dir, &fork, &head, base_head).await? {
                Ok(tree) => tree,
                Err(files) => return Ok(Some(files)),
            };
            let message = format!("Merge {} into {}", update.base, update.branch);
            let mut args: Vec<&str> = identity.iter().map(String::as_str).collect();
            args.extend([
                "commit-tree",
                &tree,
                "-p",
                &head,
                "-p",
                base_head,
                "-m",
                &message,
            ]);
            git_with_identity(dir, &args, update.identity).await?
        }
    };
    git(dir, &["update-ref", "--no-deref", "HEAD", &result]).await?;
    Ok(None)
}

/// `git merge-tree` of `ours` and `theirs` over `base`: the tree, or the conflicting files.
async fn merge_tree(
    dir: &Path,
    base: &str,
    ours: &str,
    theirs: &str,
) -> Result<Result<String, Vec<String>>, WorkerPrError> {
    let merge_base = format!("--merge-base={base}");
    let args = [
        "merge-tree",
        "--write-tree",
        "--name-only",
        "--no-messages",
        &merge_base,
        ours,
        theirs,
    ];
    match git(dir, &args).await {
        Ok(out) => Ok(Ok(out.lines().next().unwrap_or_default().to_owned())),
        Err(WorkerPrError::Git(out)) => {
            // Exit 1 is a conflict: the tree, then the conflicting files; anything else failed.
            let mut lines = out.lines();
            let tree = lines.next().unwrap_or_default();
            let files: Vec<String> = lines
                .take_while(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            if tree.len() >= 40 && tree.chars().all(|c| c.is_ascii_hexdigit()) && !files.is_empty()
            {
                Ok(Err(files))
            } else {
                Err(WorkerPrError::Git(out))
            }
        }
        Err(other) => Err(other),
    }
}

/// A commit of `tree` on `parents` with the author, date and message of `like`.
async fn commit_like(
    dir: &Path,
    identity: &[String],
    explicit: Option<(&str, &str)>,
    tree: &str,
    parents: &[&str],
    like: &str,
) -> Result<String, WorkerPrError> {
    let fields = git(
        dir,
        &[
            "log",
            "-1",
            "--format=%an%x00%ae%x00%ad",
            "--date=raw",
            like,
        ],
    )
    .await?;
    let mut parts = fields.splitn(3, '\0');
    let (name, email, date) = (
        parts.next().unwrap_or_default().to_owned(),
        parts.next().unwrap_or_default().to_owned(),
        parts.next().unwrap_or_default().to_owned(),
    );
    let message = git(dir, &["log", "-1", "--format=%B", like]).await?;
    let mut args: Vec<&str> = identity.iter().map(String::as_str).collect();
    args.extend(["commit-tree", tree]);
    for parent in parents {
        args.extend(["-p", parent]);
    }
    args.extend(["-m", &message]);
    let mut command = std::process::Command::new("git");
    crate::token_git::drop_tokens(&mut command);
    let mut cmd = Command::from(command);
    cmd.arg("-C")
        .arg(dir)
        .args(&args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", &name)
        .env("GIT_AUTHOR_EMAIL", &email)
        .env("GIT_AUTHOR_DATE", &date)
        .stdin(std::process::Stdio::null());
    if let Some((committer, address)) = explicit {
        cmd.env("GIT_COMMITTER_NAME", committer)
            .env("GIT_COMMITTER_EMAIL", address);
    }
    let out = cmd
        .output()
        .await
        .map_err(|e| WorkerPrError::Git(format!("cannot run git: {e}")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(WorkerPrError::Git(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
    }
}

/// How many conflicting commits of one rebase the changelog resolution goes through.
const MAX_CHANGELOG_STEPS: usize = 200;

/// A changelog: only ever added to, so a conflict in it is two additions at the same place.
#[must_use]
pub fn is_changelog(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    name.starts_with("changelog") || name.starts_with("changes.")
}

/// Writes every conflicting changelog in `files` with both sides kept ([`union_conflicts`]) and
/// stages it; `false` when one cannot be read back that way.
async fn resolve_changelogs(dir: &Path, files: &[String]) -> bool {
    for file in files {
        let path = dir.join(file);
        let Some(merged) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| union_conflicts(&text))
        else {
            return false;
        };
        if std::fs::write(&path, merged).is_err() || git(dir, &["add", "--", file]).await.is_err() {
            return false;
        }
    }
    true
}

/// Continues the rebase or concludes the merge after the changelogs were resolved; a rebase step
/// that is empty then (the base already had the branch's entry) is skipped.
async fn go_on(
    dir: &Path,
    kind: UpdateKind,
    prefix: &[String],
    explicit: Option<(&str, &str)>,
) -> Result<String, WorkerPrError> {
    let mut args: Vec<&str> = prefix.iter().map(String::as_str).collect();
    let identity = identity_args(dir, explicit).await;
    args.extend(identity.iter().map(String::as_str));
    match kind {
        UpdateKind::Rebase => {
            let empty = git(dir, &["diff", "--cached", "--quiet"]).await.is_ok();
            args.extend(["rebase", if empty { "--skip" } else { "--continue" }]);
        }
        UpdateKind::MergeBase => args.extend(["commit", "--no-edit"]),
    }
    git_with_identity(dir, &args, explicit).await
}

/// `text` with each conflict replaced by both sides, the side already there first and then the
/// lines of the other side it does not have yet (#1493); `None` without a well-formed conflict.
#[must_use]
pub fn union_conflicts(text: &str) -> Option<String> {
    enum Part {
        Outside,
        Ours,
        Base,
        Theirs,
    }
    let mut out = String::with_capacity(text.len());
    let (mut part, mut seen) = (Part::Outside, false);
    let (mut ours, mut theirs): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        match part {
            Part::Outside if bare.starts_with("<<<<<<< ") || bare == "<<<<<<<" => {
                part = Part::Ours;
                seen = true;
            }
            Part::Outside => out.push_str(line),
            Part::Ours if bare.starts_with("|||||||") => part = Part::Base,
            Part::Ours | Part::Base if bare == "=======" => part = Part::Theirs,
            Part::Ours => ours.push(line),
            Part::Base => {}
            Part::Theirs if bare.starts_with(">>>>>>> ") || bare == ">>>>>>>" => {
                for kept in &ours {
                    out.push_str(kept);
                }
                for added in theirs.iter().filter(|l| !ours.contains(l)) {
                    out.push_str(added);
                }
                (ours, theirs) = (Vec::new(), Vec::new());
                part = Part::Outside;
            }
            Part::Theirs => theirs.push(line),
        }
    }
    (seen && matches!(part, Part::Outside)).then_some(out)
}

/// A rebase or merge needs a committer. When `explicit` is set (care order write account, #2377),
/// it always wins over any local git config; otherwise the user's own git identity wins and only
/// when none is set is a neutral one used for this command.
async fn identity_args(dir: &Path, explicit: Option<(&str, &str)>) -> Vec<String> {
    if let Some((name, email)) = explicit {
        return vec![
            "-c".into(),
            format!("user.name={name}"),
            "-c".into(),
            format!("user.email={email}"),
        ];
    }
    if git(dir, &["var", "GIT_COMMITTER_IDENT"]).await.is_ok() {
        return Vec::new();
    }
    [
        "-c",
        "user.name=Gitoodo",
        "-c",
        "user.email=gitoodo@localhost",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

/// A local git command (no network, no credential; hooks of the worktree never see a token).
async fn git(dir: &Path, args: &[&str]) -> Result<String, WorkerPrError> {
    git_with_identity(dir, args, None).await
}

async fn git_with_identity(
    dir: &Path,
    args: &[&str],
    identity: Option<(&str, &str)>,
) -> Result<String, WorkerPrError> {
    let mut command = std::process::Command::new("git");
    crate::token_git::drop_tokens(&mut command);
    let mut cmd = Command::from(command);
    cmd.arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        // git's English texts whatever the user's language: `checkout_collision` reads them.
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null());
    if let Some((name, email)) = identity {
        cmd.env("GIT_AUTHOR_NAME", name)
            .env("GIT_AUTHOR_EMAIL", email)
            .env("GIT_COMMITTER_NAME", name)
            .env("GIT_COMMITTER_EMAIL", email);
    }
    let out = cmd
        .output()
        .await
        .map_err(|e| WorkerPrError::Git(format!("cannot run git: {e}")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(WorkerPrError::Git(format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )))
    }
}
