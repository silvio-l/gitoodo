//! The files of a repository's default branch, for agents that read the project as it is
//! (the idea interview, #2062). The person's working copy may sit on an old feature branch; what
//! the project is today is the tip of its default branch on the forge.
//!
//! [`of_default_branch`] fetches that branch into the working copy's `origin/<branch>` (bounded,
//! never asks for credentials; offline the last fetched state is used) and writes its files into
//! a folder of their own below `root`. The working copy's branch, index and files stay untouched:
//! the files come out through a separate index file, no worktree is registered.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

/// How long fetching the default branch may take before the last fetched state is used.
pub const FETCH_WAIT: Duration = Duration::from_secs(10);

/// How long writing the files may take.
const WRITE_WAIT: Duration = Duration::from_secs(60);

/// Older snapshots of a repository are removed once they are this old (an interview still
/// reading one is long over).
const KEEP_OLD: Duration = Duration::from_secs(3600);

/// A written snapshot: its folder, the branch and the commit it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub dir: PathBuf,
    pub branch: String,
    pub commit: String,
}

impl Snapshot {
    /// What the folder shows, for a prompt: "the default branch `dev` at commit 1d3f43a".
    #[must_use]
    pub fn describe(&self) -> String {
        let short: String = self.commit.chars().take(9).collect();
        format!("the default branch `{}` at commit {short}", self.branch)
    }
}

/// Fetches the default branch of the working copy at `checkout` into `origin/<branch>`
/// (bounded by [`FETCH_WAIT`], never asks for credentials) and names its commit; offline the
/// last fetched state counts. `None` when git cannot tell that commit.
pub async fn fetch_default(checkout: &Path) -> Option<(String, String)> {
    let dir = checkout.to_owned();
    let branch = tokio::task::spawn_blocking(move || crate::agent_session::default_branch(&dir))
        .await
        .ok()??;
    let remote_ref = format!("refs/remotes/origin/{branch}");
    let refspec = format!("+refs/heads/{branch}:{remote_ref}");
    if fetch(checkout, &refspec).await.is_none() {
        tracing::info!(
            event = "repo_snapshot_fetch_failed",
            "the default branch could not be fetched; its last fetched state is used"
        );
    }
    let commit = run(
        checkout,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{remote_ref}^{{commit}}"),
        ],
        &[],
        FETCH_WAIT,
    )
    .await?;
    Some((branch, commit))
}

/// Fetches `refspec` from `origin` without prompts, bounded by [`FETCH_WAIT`].
pub(crate) async fn fetch(checkout: &Path, refspec: &str) -> Option<String> {
    run(
        checkout,
        &[
            "-c",
            "credential.helper=",
            "-c",
            "core.askPass=",
            "fetch",
            "--quiet",
            "--no-tags",
            "origin",
            refspec,
        ],
        &[],
        FETCH_WAIT,
    )
    .await
}

/// The files of the default branch of the working copy at `checkout`, written below `root`
/// (`<root>/<copy>/<commit>`, reused while the branch does not move); the working copy itself
/// when its `HEAD` is that commit. `None` when git cannot tell the branch's commit or the files
/// cannot be written; the caller then reads the working copy.
pub async fn of_default_branch(checkout: &Path, root: &Path) -> Option<Snapshot> {
    let (branch, commit) = fetch_default(checkout).await?;
    // A working copy on that very commit is read as it is: nothing to copy.
    if run(checkout, &["rev-parse", "HEAD"], &[], FETCH_WAIT)
        .await
        .as_deref()
        == Some(&commit)
    {
        return Some(Snapshot {
            dir: checkout.to_owned(),
            branch,
            commit,
        });
    }
    let base = root.join(copy_key(checkout));
    let dest = base.join(&commit);
    if !dest.join(DONE).exists() {
        write_files(checkout, &commit, &base, &dest).await?;
    }
    remove_older(&base, &commit);
    Some(Snapshot {
        dir: dest,
        branch,
        commit,
    })
}

/// Marks a snapshot whose files were all written.
const DONE: &str = ".gitoodo-snapshot";

/// Writes the files of `commit` into `dest` through a temporary folder and index, so a half
/// written snapshot is never used.
async fn write_files(checkout: &Path, commit: &str, base: &Path, dest: &Path) -> Option<()> {
    std::fs::create_dir_all(base).ok()?;
    let work = tempfile::Builder::new()
        .prefix(".writing-")
        .tempdir_in(base)
        .ok()?;
    let index = work.path().join("index");
    let files = work.path().join("files");
    let index_env = index.to_string_lossy().into_owned();
    let env = [
        ("GIT_INDEX_FILE", index_env.as_str()),
        ("GIT_LFS_SKIP_SMUDGE", "1"),
    ];
    run(checkout, &["read-tree", commit], &env, WRITE_WAIT).await?;
    let prefix = format!("--prefix={}/", files.to_string_lossy().replace('\\', "/"));
    run(
        checkout,
        &["checkout-index", "--all", "--force", &prefix],
        &env,
        WRITE_WAIT,
    )
    .await?;
    std::fs::write(files.join(DONE), commit).ok()?;
    if std::fs::rename(&files, dest).is_err() && !dest.join(DONE).exists() {
        return None;
    }
    Some(())
}

/// Removes the snapshots of a copy other than `keep` that are older than [`KEEP_OLD`], and
/// leftovers of interrupted writes.
fn remove_older(base: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name() == keep {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > KEEP_OLD);
        if old {
            std::fs::remove_dir_all(entry.path()).ok();
        }
    }
}

/// A stable folder name for the working copy at `checkout`.
pub(crate) fn copy_key(checkout: &Path) -> String {
    use sha2::{Digest, Sha256};
    let path = std::fs::canonicalize(checkout).unwrap_or_else(|_| checkout.to_owned());
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    digest.iter().take(8).fold(String::new(), |mut out, b| {
        use std::fmt::Write as _;
        write!(out, "{b:02x}").ok();
        out
    })
}

/// Runs git in `dir` without prompts; its trimmed output when it succeeds within `wait`.
pub(crate) async fn run(
    dir: &Path,
    args: &[&str],
    env: &[(&str, &str)],
    wait: Duration,
) -> Option<String> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(args)
        .envs(crate::keychain_guard::QUIET_ENV.iter().copied())
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(wait, command.output())
        .await
        .ok()?
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    /// An origin with `dev` holding `new.txt`, and a clone checked out on an older branch
    /// without it.
    fn setup(tmp: &Path) -> PathBuf {
        let origin = tmp.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "dev"]);
        std::fs::write(origin.join("old.txt"), "old").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-q", "-m", "old"]);
        let clone = tmp.join("clone");
        git(
            tmp,
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        git(&clone, &["switch", "-q", "-c", "feat/stale"]);
        std::fs::write(clone.join("mine.txt"), "uncommitted").unwrap();
        std::fs::write(origin.join("new.txt"), "agy").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-q", "-m", "new"]);
        clone
    }

    #[tokio::test]
    async fn a_stale_checkout_yields_the_default_branch_tip() {
        let tmp = tempfile::tempdir().unwrap();
        let clone = setup(tmp.path());
        let root = tmp.path().join("snapshots");
        let snap = of_default_branch(&clone, &root).await.expect("snapshot");
        assert_eq!(snap.branch, "dev");
        assert_eq!(
            std::fs::read_to_string(snap.dir.join("new.txt")).unwrap(),
            "agy"
        );
        assert!(snap.dir.join("old.txt").exists());
        assert!(!snap.dir.join("mine.txt").exists());
        assert!(
            snap.describe()
                .starts_with("the default branch `dev` at commit ")
        );
        // The working copy keeps its branch, index and files.
        let head = std::process::Command::new("git")
            .arg("-C")
            .arg(&clone)
            .args(["symbolic-ref", "--short", "HEAD"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), "feat/stale");
        assert!(!clone.join("new.txt").exists());
        assert!(clone.join("mine.txt").exists());
        // The same commit is reused.
        let again = of_default_branch(&clone, &root).await.expect("again");
        assert_eq!(again, snap);
        // Once the working copy is on the tip, it is read itself.
        git(&clone, &["switch", "-q", "dev"]);
        git(&clone, &["merge", "-q", "--ff-only", "origin/dev"]);
        let own = of_default_branch(&clone, &root).await.expect("own");
        assert_eq!(own.dir, clone);
        assert_eq!(own.commit, snap.commit);
    }

    #[tokio::test]
    async fn no_snapshot_without_an_origin() {
        let tmp = tempfile::tempdir().unwrap();
        let alone = tmp.path().join("alone");
        std::fs::create_dir_all(&alone).unwrap();
        git(&alone, &["init", "-q"]);
        assert!(
            of_default_branch(&alone, &tmp.path().join("s"))
                .await
                .is_none()
        );
    }
}
