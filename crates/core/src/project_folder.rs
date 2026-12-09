//! The local folder of a new project (#1653): what a chosen folder holds, and filling a new, empty
//! forge repository from it.
//!
//! A missing or empty folder is cloned into once the repository exists ([`FolderCheck::Clone`]).
//! A folder with files becomes the repository's first push ([`FolderCheck::Publish`]): a plain
//! folder gets `git init` on the base branch and one commit of everything `.gitignore` lets in; a
//! repository keeps its history and only gains `origin`. The commit that is pushed is never one
//! that holds files that look like secrets (`.env`, private keys), unless the person confirmed
//! them. Nothing is rewritten, nothing is force-pushed, and a folder that is a clone of another
//! repository or lies inside one is refused.
//!
//! The push takes the hardened token route ([`crate::token_git::Scratch`]): `origin` stays the
//! plain account URL, and the token never reaches `.git/config`, a file or an error text.

use crate::repo_clone::same_repo;
use crate::token_git::{self, Credentials, Scratch};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Files at or above this size are named in the check: forges refuse or warn about them.
pub const LARGE_FILE: u64 = 50 * 1024 * 1024;
/// At most this many secret or large files are named; the count says the rest.
const NAMED: usize = 20;
/// The message of the first commit of a plain folder.
pub const FIRST_COMMIT: &str = "Initial commit";

/// What a chosen folder means for a new repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FolderCheck {
    /// Missing or empty: the new repository is cloned into it.
    Clone,
    /// Holds files: they become the new repository's first push.
    Publish {
        /// The folder is no repository yet; `git init` on the base branch comes first.
        init: bool,
        /// A first commit of the folder's files is made (a plain folder, or a repository
        /// without commits).
        commit: bool,
        /// Files the pushed commit holds.
        files: usize,
        /// Whether the folder has a `.gitignore`.
        gitignore: bool,
        /// Files of the pushed commit that look like secrets (first [`NAMED`]).
        secrets: Vec<String>,
        /// Files of the pushed commit of [`LARGE_FILE`] or more (first [`NAMED`]).
        large: Vec<String>,
        /// A repository with changes that are not committed; they are not pushed.
        uncommitted: bool,
        /// The branch a repository has checked out; its commit is pushed as the base branch.
        branch: Option<String>,
    },
    /// Left alone, with the reason.
    Refused {
        reason: Refusal,
        /// The other repository's address (credentials removed) for [`Refusal::Foreign`].
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The path is a file or cannot be read.
    NotFolder,
    /// The folder lies inside another repository (not at its top).
    InsideRepo,
    /// The folder is a clone of another repository.
    Foreign,
    /// Nothing in the folder would be committed (everything is ignored).
    NoFiles,
}

/// Why filling the repository from the folder failed. `message` never holds a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishError {
    /// The folder changed since the check and is no longer one to publish.
    Refused(Refusal),
    /// The commit would hold files that look like secrets and the person did not confirm them.
    Secrets(Vec<String>),
    /// The forge already holds other commits on the base branch.
    Rejected(String),
    /// Any other git failure.
    Git(String),
}

impl PublishError {
    /// Stable code for the app's texts.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Refused(Refusal::NotFolder) => "folder_not_folder",
            Self::Refused(Refusal::InsideRepo) => "folder_inside_repo",
            Self::Refused(Refusal::Foreign) => "folder_foreign",
            Self::Refused(Refusal::NoFiles) => "folder_no_files",
            Self::Secrets(_) => "folder_secrets",
            Self::Rejected(_) => "push_rejected",
            Self::Git(_) => "git_failed",
        }
    }

    /// Readable detail: the secret files or git's first line.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Refused(_) => String::new(),
            Self::Secrets(files) => files.join(", "),
            Self::Rejected(text) | Self::Git(text) => text.clone(),
        }
    }
}

/// Whether `path` (relative, `/`-separated) looks like a file that holds a secret: env files
/// (`.env`, `.env.local`, `api.env`; not `.env.example` and the like), private keys and
/// certificates, keychain and password-safe exports, and token, credential and secret files
/// (`token`, `github_token.txt`, `api.token`, `credentials`, `secrets.yml`, `.git-credentials`).
/// A document about tokens (`token-guide.md`) is no secret file.
#[must_use]
pub fn looks_secret(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let example = [".example", ".sample", ".template", ".dist", ".defaults"]
        .iter()
        .any(|s| name.ends_with(s));
    let env = !example && (name == ".env" || name.starts_with(".env.") || name.ends_with(".env"));
    let key = [
        ".pem",
        ".key",
        ".p8",
        ".p12",
        ".pfx",
        ".keystore",
        ".jks",
        ".ppk",
        ".gpg",
        ".keychain",
        ".keychain-db",
        ".kdbx",
        ".token",
        ".credentials",
    ]
    .iter()
    .any(|ext| name.ends_with(ext));
    let ssh = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].contains(&name.as_str());
    let named = [
        "credentials.json",
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        "secrets.json",
        "secrets.yml",
        "secrets.yaml",
    ]
    .contains(&name.as_str());
    // Files whose whole name says what they hold, plain or as data (not a document about it).
    let (stem, ext) = name.split_once('.').unwrap_or((name.as_str(), ""));
    let data = ["", "txt", "json", "yml", "yaml", "toml"].contains(&ext);
    let holder = [
        "token",
        "tokens",
        "credential",
        "credentials",
        "secret",
        "secrets",
        "password",
        "passwords",
    ]
    .iter()
    .any(|word| {
        stem == *word || stem.ends_with(&format!("_{word}")) || stem.ends_with(&format!("-{word}"))
    });
    env || key || ssh || named || (data && holder)
}

/// Git without inherited `GIT_*` variables or prompts, in `dir`.
fn git_in(dir: &Path) -> Command {
    token_git::local_command(dir)
}

fn output(mut command: Command) -> Option<String> {
    let out = command.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn split_nul(text: &str) -> Vec<String> {
    text.split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The paths a commit of everything in `dir` would hold (respecting `.gitignore`), for a folder
/// that is no repository: git reads the folder through a throwaway git directory.
fn plain_files(dir: &Path) -> Option<Vec<String>> {
    let scratch = tempfile::tempdir().ok()?;
    let git_dir = scratch.path().join("git");
    let mut init = Command::new("git");
    token_git::scrub_env(&mut init);
    init.arg("init").arg("--quiet").arg("--bare").arg(&git_dir);
    output(init)?;
    let mut list = Command::new("git");
    token_git::scrub_env(&mut list);
    list.arg("--git-dir")
        .arg(&git_dir)
        .arg("--work-tree")
        .arg(dir)
        .args(["ls-files", "-z", "--others", "--exclude-standard"])
        .env("GIT_TERMINAL_PROMPT", "0");
    output(list).map(|t| split_nul(&t))
}

/// The paths of the commit [`publish`] pushes for a repository at `dir`.
fn repo_files(dir: &Path, has_commit: bool) -> Option<Vec<String>> {
    let mut tracked = git_in(dir);
    tracked.args(["ls-files", "-z"]);
    let mut files = split_nul(&output(tracked)?);
    if !has_commit {
        let mut others = git_in(dir);
        others.args(["ls-files", "-z", "--others", "--exclude-standard"]);
        files.extend(split_nul(&output(others)?));
    }
    Some(files)
}

fn first(files: impl Iterator<Item = String>) -> Vec<String> {
    files.take(NAMED).collect()
}

fn large_files(dir: &Path, files: &[String]) -> Vec<String> {
    first(
        files
            .iter()
            .filter(|f| {
                std::fs::metadata(dir.join(f)).is_ok_and(|m| m.is_file() && m.len() >= LARGE_FILE)
            })
            .cloned(),
    )
}

/// Looks at `dir` for a new repository `full_name` on the forge at `base_url` (blocking: runs
/// git). Changes nothing.
#[must_use]
pub fn check(dir: &Path, base_url: &str, full_name: &str) -> FolderCheck {
    check_for(dir, base_url, full_name, None)
}

/// [`check`], also taking `own` (the exact address [`publish`] sets) as this repository's.
fn check_for(dir: &Path, base_url: &str, full_name: &str, own: Option<&str>) -> FolderCheck {
    let refused = |reason| FolderCheck::Refused {
        reason,
        detail: None,
    };
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return FolderCheck::Clone;
    };
    if !meta.is_dir() {
        return refused(Refusal::NotFolder);
    }
    match std::fs::read_dir(dir).map(|mut entries| entries.next().is_none()) {
        Ok(true) => return FolderCheck::Clone,
        Ok(false) => {}
        Err(_) => return refused(Refusal::NotFolder),
    }
    let mut cdup = git_in(dir);
    cdup.args(["rev-parse", "--show-cdup"]);
    let top = output(cdup).map(|t| t.trim().to_owned());
    let (init, commit, files, uncommitted, branch) = match top {
        Some(up) if !up.is_empty() => return refused(Refusal::InsideRepo),
        Some(_) => {
            let mut origin = git_in(dir);
            origin.args(["config", "--get", "remote.origin.url"]);
            if let Some(remote) = output(origin).map(|t| t.trim().to_owned())
                && !remote.is_empty()
                && !same_repo(&remote, base_url, full_name)
                && own != Some(remote.as_str())
            {
                return FolderCheck::Refused {
                    reason: Refusal::Foreign,
                    detail: Some(crate::repo_clone::strip_userinfo(&remote)),
                };
            }
            let mut head = git_in(dir);
            head.args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
            let has_commit = output(head).is_some();
            let mut status = git_in(dir);
            status.args(["status", "--porcelain", "--untracked-files=normal"]);
            let dirty = has_commit && output(status).is_some_and(|t| !t.trim().is_empty());
            let mut name = git_in(dir);
            name.args(["symbolic-ref", "--quiet", "--short", "HEAD"]);
            let branch = output(name)
                .map(|t| t.trim().to_owned())
                .filter(|b| !b.is_empty());
            let Some(files) = repo_files(dir, has_commit) else {
                return refused(Refusal::NotFolder);
            };
            (false, !has_commit, files, dirty, branch)
        }
        None => {
            let Some(files) = plain_files(dir) else {
                return refused(Refusal::NotFolder);
            };
            (true, true, files, false, None)
        }
    };
    if files.is_empty() {
        return refused(Refusal::NoFiles);
    }
    FolderCheck::Publish {
        init,
        commit,
        gitignore: dir.join(".gitignore").is_file(),
        secrets: first(files.iter().filter(|f| looks_secret(f)).cloned()),
        large: large_files(dir, &files),
        files: files.len(),
        uncommitted,
        branch,
    }
}

/// Name and address of the first commit's author when git has none configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub email: String,
}

async fn run(command: Command) -> Result<String, PublishError> {
    token_git::local_output(command)
        .await
        .map_err(|e| PublishError::Git(e.to_string()))
}

/// The folder and what it is pushed to.
pub struct Destination<'a> {
    /// The plain account URL of the new repository (no credentials).
    pub url: &'a str,
    /// The forge's address and the repository's full name, to tell its own `origin` apart.
    pub base_url: &'a str,
    pub full_name: &'a str,
    /// The base branch the commit is pushed to.
    pub branch: &'a str,
}

/// Fills the new, empty repository at `to` from `dir`: `git init` and a first commit where
/// needed, `origin` set to the plain URL, the commit pushed to the base branch (never forced).
/// Running it again after a failure goes on where it stopped; a second run after success
/// changes nothing.
///
/// # Errors
/// [`PublishError`]: a folder that changed into one that is refused, secret-looking files
/// without `allow_secrets`, a forge branch that already holds other commits, or any git failure.
pub async fn publish(
    dir: &Path,
    to: &Destination<'_>,
    login: Credentials<'_>,
    author: &Author,
    allow_secrets: bool,
) -> Result<(), PublishError> {
    let found = {
        let (dir, base, name, own) = (
            dir.to_path_buf(),
            to.base_url.to_owned(),
            to.full_name.to_owned(),
            to.url.to_owned(),
        );
        tokio::task::spawn_blocking(move || check_for(&dir, &base, &name, Some(&own)))
            .await
            .map_err(|e| PublishError::Git(e.to_string()))?
    };
    let (init, commit, secrets) = match found {
        FolderCheck::Publish {
            init,
            commit,
            secrets,
            ..
        } => (init, commit, secrets),
        FolderCheck::Refused { reason, .. } => return Err(PublishError::Refused(reason)),
        FolderCheck::Clone => return Err(PublishError::Refused(Refusal::NoFiles)),
    };
    if !allow_secrets && !secrets.is_empty() {
        return Err(PublishError::Secrets(secrets));
    }
    if init {
        let mut command = git_in(dir);
        command.args(["init", "--quiet"]);
        run(command).await?;
        let mut head = git_in(dir);
        head.args(["symbolic-ref", "HEAD", &format!("refs/heads/{}", to.branch)]);
        run(head).await?;
    }
    if commit {
        first_commit(dir, author).await?;
    }
    let mut head = git_in(dir);
    head.args(["rev-parse", "--verify", "HEAD^{commit}"]);
    let sha = run(head).await?;
    let mut origin = git_in(dir);
    origin.args(["config", "--get", "remote.origin.url"]);
    if token_git::local_output(origin)
        .await
        .map_or(true, |o| o.is_empty())
    {
        let mut add = git_in(dir);
        add.args(["remote", "add", "origin", to.url]);
        run(add).await?;
    }
    let dst = format!("refs/heads/{}", to.branch);
    let scratch = Scratch::new(to.url, Some(dir)).map_err(|e| PublishError::Git(e.to_string()))?;
    let remote_head = match scratch.push(&sha, &dst, None, login).await {
        Ok(_) => sha,
        Err(err) => {
            let text = err.to_string();
            let lower = text.to_ascii_lowercase();
            if !lower.contains("rejected") && !lower.contains("fetch first") {
                return Err(PublishError::Git(text));
            }
            already_published(&scratch, &sha, &dst, login)
                .await
                .ok_or(PublishError::Rejected(text))?
        }
    };
    // The copy knows what the forge holds now, as after a fetch.
    let mut tracking = git_in(dir);
    tracking.args([
        "update-ref",
        &format!("refs/remotes/origin/{}", to.branch),
        &remote_head,
    ]);
    run(tracking).await?;
    let mut current = git_in(dir);
    current.args(["symbolic-ref", "--quiet", "--short", "HEAD"]);
    if token_git::local_output(current).await.ok().as_deref() == Some(to.branch) {
        for (key, value) in [
            (format!("branch.{}.remote", to.branch), "origin".to_owned()),
            (format!("branch.{}.merge", to.branch), dst.clone()),
        ] {
            let mut set = git_in(dir);
            set.args(["config", &key, &value]);
            run(set).await?;
        }
    }
    Ok(())
}

/// Setup may have committed to the target branch since the folder's first push. Check the
/// fetched history before accepting a rejected push as already complete.
async fn already_published(
    scratch: &Scratch,
    local_head: &str,
    remote_ref: &str,
    login: Credentials<'_>,
) -> Option<String> {
    const FETCHED: &str = "refs/heads/setup-remote";
    scratch.seed("refs/heads/setup-local", local_head);
    scratch
        .fetch(&format!("{remote_ref}:{FETCHED}"), login)
        .await
        .ok()?;
    let head = scratch.resolve(FETCHED).await.ok()?;
    let mut ancestry = scratch.local();
    ancestry.args(["merge-base", "--is-ancestor", local_head, &head]);
    token_git::local_output(ancestry).await.ok()?;
    Some(head)
}

/// Commits everything `.gitignore` lets in, with the configured author or `author`. Hooks do
/// not run: the commit is the folder as it is.
async fn first_commit(dir: &Path, author: &Author) -> Result<(), PublishError> {
    let mut add = git_in(dir);
    add.args(["add", "--all"]);
    run(add).await?;
    let mut email = git_in(dir);
    email.args(["config", "--get", "user.email"]);
    let configured = token_git::local_output(email)
        .await
        .is_ok_and(|e| !e.is_empty());
    let mut command = git_in(dir);
    if !configured {
        command.args([
            "-c",
            &format!("user.name={}", author.name),
            "-c",
            &format!("user.email={}", author.email),
        ]);
    }
    command.args([
        "-c",
        "core.hooksPath=/dev/null",
        "commit",
        "--quiet",
        "--no-verify",
        "-m",
        FIRST_COMMIT,
    ]);
    run(command).await?;
    Ok(())
}

/// The folder a new project is cloned into by default: `<clone root>/<owner>/<name>`.
#[must_use]
pub fn suggested(clone_root: &str, home: &Path, full_name: &str) -> PathBuf {
    crate::repo_clone::clone_dir(clone_root, home, full_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_looking_names() {
        for path in [
            ".env",
            "app/.env.local",
            "certs/server.pem",
            "AuthKey_X.p8",
            "id_ed25519",
            "config/credentials.json",
            ".npmrc",
            "cloudflare/api.env",
            "github_token",
            "api-token.txt",
            "deploy.token",
            "aws/credentials",
            ".git-credentials",
            "login.keychain-db",
            "vault.kdbx",
            "service-password.json",
        ] {
            assert!(looks_secret(path), "{path}");
        }
        for path in [
            ".env.example",
            "app/.env.sample",
            "README.md",
            "src/keys.rs",
            "environment.ts",
            "id_rsa.pub",
            "token-guide.md",
            "docs/token-efficiency.md",
            "secrets.md",
            "app.env.example",
            "src/token.rs",
        ] {
            assert!(!looks_secret(path), "{path}");
        }
    }

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(
            PublishError::Secrets(vec![".env".into()]).code(),
            "folder_secrets"
        );
        assert_eq!(
            PublishError::Refused(Refusal::Foreign).code(),
            "folder_foreign"
        );
        assert_eq!(
            PublishError::Rejected(String::new()).code(),
            "push_rejected"
        );
        assert_eq!(
            PublishError::Secrets(vec!["a".into(), "b".into()]).message(),
            "a, b"
        );
    }
}
