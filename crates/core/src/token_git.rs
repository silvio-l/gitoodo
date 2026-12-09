//! The one way a forge token reaches `git` (release-gate review, H2).
//!
//! A worker writes freely in its worktree and, through the shared git directory, in the clone it
//! was cut from: hooks, `core.fsmonitor`, filters, `url.*.insteadOf`, `http.proxy`, credential
//! helpers, `include.path` – every one of them runs code or redirects traffic in any git process
//! that reads that configuration. A token-carrying git process therefore never runs in a
//! worker-writable repository. It runs in a **scratch git directory** this process creates below
//! Gitoodo's temp root ([`crate::hygiene::temp`]) and writes the configuration of itself:
//!
//! - `GIT_DIR` is the scratch folder; refs, `config`, hooks and `FETCH_HEAD` live there.
//! - `GIT_OBJECT_DIRECTORY` is the object store of the checkout being served (objects are data,
//!   never configuration), so a fetch lands right where the checkout reads and a push finds the
//!   worker's commits without copying them.
//! - System and global configuration are switched off (`GIT_CONFIG_NOSYSTEM`,
//!   `GIT_CONFIG_GLOBAL=/dev/null`); inherited `GIT_*` variables (another `GIT_DIR`,
//!   `GIT_CONFIG_PARAMETERS`, `GIT_SSH_COMMAND`, …) and `GITOODO_TOKEN_*` are removed; hooks,
//!   fsmonitor, credential helpers, submodule recursion and automatic maintenance are switched
//!   off on the command line as well.
//! - Only the transport of the address Gitoodo built from the account (`https`) is allowed
//!   (`GIT_ALLOW_PROTOCOL`), so no `ext::` or other remote helper can start.
//! - The askpass helper answers only prompts for the host of that address
//!   ([`ASKPASS_HOST_ENV`], [`crate::worker_pr::askpass_answer`]).
//!
//! What a checkout needs afterwards (move `origin/<base>`, check out files) runs there without a
//! token. Proxies and extra CA certificates come from the environment of the service
//! (`HTTPS_PROXY`, `GIT_SSL_CAINFO`, …), never from a git configuration file a worker could edit.
//! Without such a proxy on macOS, a forge on the local network is reached through this process's
//! relay ([`crate::lan_relay`]), because macOS may refuse the git child the local network.

use crate::secrets::{SERVICE_TOKEN_ENV_PREFIX, Token};
use crate::worker_pr::{
    ASKPASS_TOKEN_ENV, ASKPASS_USER_ENV, WorkerPrError, askpass_command, explain_git_failure,
};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Host (and port, when not the default) the askpass helper may answer for.
pub const ASKPASS_HOST_ENV: &str = "GITOODO_ASKPASS_HOST";

/// The login a token-carrying git call uses: git user name, token, path of the askpass helper
/// (the `gitoodo` binary).
pub type Credentials<'a> = (&'a str, &'a Token, &'a Path);

/// Inherited variables kept although they start with `GIT_`: certificate locations of the
/// service's own environment (a corporate CA), which a worker cannot change.
const KEPT_GIT_ENV: [&str; 2] = ["GIT_SSL_CAINFO", "GIT_SSL_CAPATH"];

/// Configuration on the command line of every token-carrying call. Command-line values win over
/// any file and are passed on to the git processes git itself starts.
// No `credential.interactive=false`: since git 2.46 it also stops git from asking the askpass
// helper, so every token-carrying call fails with "unable to get password from user"
// (`GIT_TERMINAL_PROMPT=0` already rules out a terminal prompt).
const HARDENING: [&str; 14] = [
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "core.askPass=",
    "credential.helper=",
    "submodule.recurse=false",
    "fetch.recurseSubmodules=false",
    "push.recurseSubmodules=no",
    "gc.auto=0",
    "maintenance.auto=false",
    "fetch.writeCommitGraph=false",
    "core.alternateRefsCommand=",
    "protocol.allow=never",
    // A forge that stops sending (a stalled connection, a hung proxy) ends the transfer instead
    // of keeping the call waiting (#2792): less than 1 KiB/s for a minute is a stall.
    "http.lowSpeedLimit=1024",
    "http.lowSpeedTime=60",
];

/// Longest a token-carrying git call may run before it is ended (#2792): the backstop for a
/// stall the HTTP settings above do not see (a connection that never answers, a git that waits
/// on something else). Generous, so the first fetch of a large history still fits.
pub const NETWORK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// `host` or `host:port` of `url` (lower case), the only one the askpass helper answers for.
/// Empty for an address without host (`file://` in tests).
#[must_use]
pub fn askpass_host(url: &str) -> String {
    url::Url::parse(url).ok().map_or_else(String::new, |u| {
        let host = u.host_str().unwrap_or_default().to_ascii_lowercase();
        match u.port() {
            Some(port) => format!("{host}:{port}"),
            None => host,
        }
    })
}

/// The transport `url` needs, the only one git may use (`GIT_ALLOW_PROTOCOL`).
///
/// # Errors
/// `Invalid` for anything but an `http(s)` address (and `file` for local test servers).
fn allowed_protocol(url: &str) -> Result<String, WorkerPrError> {
    let scheme = url::Url::parse(url)
        .map(|u| u.scheme().to_owned())
        .map_err(|_| WorkerPrError::Invalid("the remote address is not a valid URL".into()))?;
    if matches!(scheme.as_str(), "https" | "http" | "file") {
        Ok(scheme)
    } else {
        Err(WorkerPrError::Invalid(format!(
            "refusing to send the account's token over `{scheme}`"
        )))
    }
}

/// Removes what a git child must not inherit: all `GIT_*` variables (except
/// [`KEPT_GIT_ENV`]), the service's tokens and other askpass programs.
pub fn scrub_env(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        let Some(name) = key.to_str() else { continue };
        let git = name.starts_with("GIT_") && !KEPT_GIT_ENV.contains(&name);
        if git
            || name.starts_with(SERVICE_TOKEN_ENV_PREFIX)
            || name.starts_with("GITOODO_ASKPASS_")
            || name == "SSH_ASKPASS"
            || name == "GITOODO_WORKER_CAPABILITY"
        {
            command.env_remove(&key);
        }
    }
}

/// Removes the service's tokens (`GITOODO_TOKEN_*`) and Gitoodo's askpass variables from the
/// environment of a child that runs in a worker-writable place (hooks of a local git step).
pub fn drop_tokens(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(|name| {
            name.starts_with(SERVICE_TOKEN_ENV_PREFIX) || name.starts_with("GITOODO_ASKPASS_")
        }) {
            command.env_remove(&key);
        }
    }
}

/// A git command without token for local steps next to a token-carrying one (resolve a ref, move
/// `origin/<base>`): no prompt, no lazy fetch, nothing inherited from another git.
#[must_use]
pub fn local_command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    scrub_env(&mut command);
    command
        .arg("-C")
        .arg(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null());
    command
}

/// A scratch git directory that only this process configures (see the module docs). Removed with
/// everything in it when dropped.
pub struct Scratch {
    dir: tempfile::TempDir,
    objects: Option<PathBuf>,
    url: String,
}

impl Scratch {
    /// A scratch directory for `url`. With `checkout`, git reads and writes the object store of
    /// that checkout (its common git directory, so a worktree shares the clone's objects).
    ///
    /// # Errors
    /// `Invalid` for an address git may not use, `Git` when the folder cannot be made or the
    /// checkout is no git repository.
    pub fn new(url: &str, checkout: Option<&Path>) -> Result<Self, WorkerPrError> {
        allowed_protocol(url)?;
        let objects = checkout.map(common_objects).transpose()?;
        let dir = crate::hygiene::temp::scratch("git")
            .map_err(|e| WorkerPrError::Git(format!("cannot create a scratch folder: {e}")))?;
        let root = dir.path();
        for sub in ["objects/info", "objects/pack", "refs/heads", "refs/tags"] {
            std::fs::create_dir_all(root.join(sub))
                .map_err(|e| WorkerPrError::Git(format!("cannot prepare a scratch folder: {e}")))?;
        }
        let quoted = url.replace('\\', "\\\\").replace('"', "\\\"");
        // The checkout may be a partial clone (#755): missing objects are fetched from `url`,
        // with this configuration and the hardened environment.
        let config = format!(
            "[core]\n\trepositoryformatversion = 1\n\tbare = true\n\thooksPath = /dev/null\n\
             \tfsmonitor = false\n[extensions]\n\tpartialClone = origin\n[remote \"origin\"]\n\
             \turl = \"{quoted}\"\n\tpromisor = true\n[gc]\n\tauto = 0\n[maintenance]\n\
             \tauto = false\n"
        );
        let write = |name: &str, text: &str| {
            std::fs::write(root.join(name), text)
                .map_err(|e| WorkerPrError::Git(format!("cannot prepare a scratch folder: {e}")))
        };
        write("HEAD", "ref: refs/heads/main\n")?;
        write("config", &config)?;
        // A shallow checkout's boundary, so git does not look for the parents it never had.
        if let Some(objects) = &objects
            && let Some(common) = objects.parent()
            && let Ok(shallow) = std::fs::read_to_string(common.join("shallow"))
        {
            write("shallow", &shallow)?;
        }
        Ok(Self {
            dir,
            objects,
            url: url.to_owned(),
        })
    }

    /// The scratch git directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Sets the ref `name` of the scratch directory to `sha` (an object the checkout has), so
    /// a fetch can tell the server what is there already. Odd names or values are skipped.
    pub fn seed(&self, name: &str, sha: &str) {
        let valid_sha = matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit());
        let valid_name = name.starts_with("refs/")
            && !name.contains("..")
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'));
        if valid_sha && valid_name {
            let path = self.dir.path().join(name);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(path, format!("{sha}\n"));
        }
    }

    /// A git command in the scratch directory without token (read the result of a fetch).
    #[must_use]
    pub fn local(&self) -> Command {
        let mut command = Command::new("git");
        scrub_env(&mut command);
        self.place(&mut command);
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .stdin(Stdio::null());
        command
    }

    /// The token-carrying git command with `args` (see the module docs).
    ///
    /// # Errors
    /// `Invalid` for an askpass path git cannot start.
    pub fn command(
        &self,
        args: &[String],
        login: Credentials<'_>,
    ) -> Result<Command, WorkerPrError> {
        let mut command = hardened(&self.url, login)?;
        self.place(&mut command);
        command.args(args);
        Ok(command)
    }

    fn place(&self, command: &mut Command) {
        command.env("GIT_DIR", self.dir.path());
        if let Some(objects) = &self.objects {
            command.env("GIT_OBJECT_DIRECTORY", objects);
        }
    }

    /// Fetches `refspec` from the address; returns git's output.
    ///
    /// # Errors
    /// `Git` with a readable reason (the token removed).
    pub async fn fetch(
        &self,
        refspec: &str,
        login: Credentials<'_>,
    ) -> Result<String, WorkerPrError> {
        let args: Vec<String> = ["fetch", "--no-tags", "--quiet", "--no-write-fetch-head"]
            .iter()
            .map(|s| (*s).to_owned())
            .chain([self.url.clone(), refspec.to_owned()])
            .collect();
        run(self.command(&args, login)?, login.1).await
    }

    /// Pushes the commit `sha` to `dst` (a full ref name) of the address, replacing the remote
    /// value only while it is `lease` when given; never a force push otherwise.
    ///
    /// # Errors
    /// `Git` with git's output (the token removed) when the push fails or the lease no longer
    /// holds.
    pub async fn push(
        &self,
        sha: &str,
        dst: &str,
        lease: Option<&str>,
        login: Credentials<'_>,
    ) -> Result<String, WorkerPrError> {
        let args = push_arguments(&self.url, sha, dst, lease);
        run(self.command(&args, login)?, login.1).await
    }

    /// The value of the ref `name` in the scratch directory.
    ///
    /// # Errors
    /// `Git` when it is missing.
    pub async fn resolve(&self, name: &str) -> Result<String, WorkerPrError> {
        let mut command = self.local();
        command.args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{name}^{{commit}}"),
        ]);
        local_output(command).await
    }
}

/// The arguments of [`Scratch::push`]: `sha` to `dst` of `url`, with exactly one
/// `--force-with-lease=<dst>:<lease>` when `lease` is given and never `--force` (#1644).
#[must_use]
pub fn push_arguments(url: &str, sha: &str, dst: &str, lease: Option<&str>) -> Vec<String> {
    let mut args = vec!["push".to_owned(), "--porcelain".to_owned()];
    if let Some(expected) = lease {
        args.push(format!("--force-with-lease={dst}:{expected}"));
    }
    args.extend([url.to_owned(), format!("{sha}:{dst}")]);
    args
}

/// Absolute object directory of the repository at `dir` (its common git directory).
///
/// # Errors
/// `Git` when `dir` is no git repository.
pub fn common_objects(dir: &Path) -> Result<PathBuf, WorkerPrError> {
    let out = local_command(dir)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .map_err(|e| WorkerPrError::Git(format!("cannot run git: {e}")))?;
    if !out.status.success() {
        return Err(WorkerPrError::Git(format!(
            "{} is no git repository",
            dir.display()
        )));
    }
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    Ok(common.join("objects"))
}

/// The bare hardened token-carrying git command (no repository): environment and configuration
/// of the module docs.
///
/// # Errors
/// `Invalid` for an address git may not use or an askpass path git cannot start.
pub fn hardened(url: &str, login: Credentials<'_>) -> Result<Command, WorkerPrError> {
    let (user, token, askpass) = login;
    let protocol = allowed_protocol(url)?;
    let program = askpass_command(askpass)?;
    let mut command = Command::new("git");
    scrub_env(&mut command);
    for setting in HARDENING {
        command.args(["-c", setting]);
    }
    command.args(["-c", &format!("protocol.{protocol}.allow=always")]);
    if cfg!(windows) {
        // Without the system configuration Git for Windows has no CA bundle setting; the
        // Windows certificate store is the one the user's machine trusts.
        command.args(["-c", "http.sslBackend=schannel"]);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", &protocol)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", program)
        .env(ASKPASS_USER_ENV, user)
        .env(ASKPASS_TOKEN_ENV, token.expose())
        .env(ASKPASS_HOST_ENV, askpass_host(url))
        .stdin(Stdio::null());
    // macOS: a forge on the local network through this process's relay (Local Network privacy).
    crate::lan_relay::apply(&mut command, &crate::lan_relay::git_proxy_config(url));
    Ok(command)
}

fn text_of(output: &std::process::Output, token: &Token) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .replace(token.expose(), "***")
    .trim()
    .to_owned()
}

/// Runs a token-carrying command; git's output with the token removed. Ended after
/// [`NETWORK_TIMEOUT`].
///
/// # Errors
/// `Git` with a readable reason when git fails, cannot start or runs too long.
pub async fn run(command: Command, token: &Token) -> Result<String, WorkerPrError> {
    run_within(command, token, NETWORK_TIMEOUT).await
}

/// [`run`] with the time limit `limit`.
///
/// # Errors
/// As [`run`].
pub async fn run_within(
    mut command: Command,
    token: &Token,
    limit: std::time::Duration,
) -> Result<String, WorkerPrError> {
    own_group(&mut command);
    #[cfg(windows)]
    let job = {
        use std::os::windows::process::CommandExt as _;
        const CREATE_SUSPENDED: u32 = 0x0000_0004;
        command.creation_flags(CREATE_SUSPENDED);
        gitoodo_pipe_security::ChildJob::kill_on_close().map_err(cannot_run_git)?
    };
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true);
    #[cfg(unix)]
    let (child, group) = spawn_group(|| command.spawn(), tokio::process::Child::id)?;
    #[cfg(not(unix))]
    let child = command.spawn().map_err(cannot_run_git)?;
    #[cfg(windows)]
    {
        let pid = child
            .id()
            .ok_or_else(|| cannot_run_git(std::io::Error::other("missing child PID")))?;
        job.assign_and_resume(pid).map_err(cannot_run_git)?;
    }
    let output = child.wait_with_output();
    tokio::pin!(output);
    // Drop the group guard before the output future drops the direct child.
    #[cfg(unix)]
    let group = group;
    let output = tokio::time::timeout(limit, &mut output)
        .await
        .map_err(|_| timed_out(limit))?
        .map_err(cannot_run_git)?;
    #[cfg(unix)]
    group.finished();
    finish(&output, token)
}

/// [`run`] for blocking callers, with `input` on git's stdin.
///
/// # Errors
/// As [`run`].
pub fn run_blocking(
    command: Command,
    token: &Token,
    input: Option<&str>,
) -> Result<String, WorkerPrError> {
    run_blocking_within(command, token, input, NETWORK_TIMEOUT)
}

/// [`run_blocking`] with the time limit `limit`.
///
/// # Errors
/// As [`run`].
pub fn run_blocking_within(
    mut command: Command,
    token: &Token,
    input: Option<&str>,
    limit: std::time::Duration,
) -> Result<String, WorkerPrError> {
    own_group(&mut command);
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    let job = gitoodo_pipe_security::ChildJob::kill_on_close().map_err(cannot_run_git)?;
    #[cfg(windows)]
    let mut child = job.spawn(&mut command).map_err(cannot_run_git)?;
    #[cfg(unix)]
    let (mut child, group) = spawn_group(|| command.spawn(), |child| Some(child.id()))?;
    #[cfg(not(any(unix, windows)))]
    let mut child = command.spawn().map_err(cannot_run_git)?;
    let deadline = std::time::Instant::now() + limit;
    // Writer and readers on their own threads: git may wait on a full pipe, and a hung git
    // must not keep this thread from noticing the time limit.
    let written = if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let (tx, rx) = std::sync::mpsc::channel();
        let text = text.to_owned();
        std::thread::spawn(move || {
            let result = stdin.write_all(text.as_bytes());
            drop(stdin);
            let _ = tx.send(result);
        });
        Some(rx)
    } else {
        None
    };
    let reader = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        let (tx, rx) = std::sync::mpsc::channel();
        if let Some(mut pipe) = pipe {
            std::thread::spawn(move || {
                let _ = tx.send(read_git_pipe(&mut pipe));
            });
        } else {
            let _ = tx.send(Ok(Vec::new()));
        }
        rx
    };
    let stdout = reader(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = reader(child.stderr.take().map(|p| Box::new(p) as _));
    let waited = (|| -> std::io::Result<Option<std::process::Output>> {
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            std::thread::sleep(std::time::Duration::from_millis(20).min(remaining));
        };
        // The helper may still hold the pipes after git has exited.
        if let Some(written) = written
            && receive_git_pipe(written, deadline)?.is_none()
        {
            return Ok(None);
        }
        let Some(stdout) = receive_git_pipe(stdout, deadline)? else {
            return Ok(None);
        };
        let Some(stderr) = receive_git_pipe(stderr, deadline)? else {
            return Ok(None);
        };
        Ok(Some(std::process::Output {
            status,
            stdout,
            stderr,
        }))
    })();
    let error = match waited {
        Ok(Some(output)) => {
            #[cfg(unix)]
            group.finished();
            return finish(&output, token);
        }
        Ok(None) => timed_out(limit),
        Err(error) => cannot_run_git(error),
    };
    #[cfg(unix)]
    drop(group);
    #[cfg(windows)]
    drop(job);
    let _ = child.kill();
    // Reap without letting another wait extend the caller's deadline.
    if !matches!(child.try_wait(), Ok(Some(_))) {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Err(error)
}

fn cannot_run_git(error: std::io::Error) -> WorkerPrError {
    WorkerPrError::Git(format!("cannot run git: {error}"))
}

fn read_git_pipe(mut pipe: impl std::io::Read) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn receive_git_pipe<T>(
    receiver: std::sync::mpsc::Receiver<std::io::Result<T>>,
    deadline: std::time::Instant,
) -> std::io::Result<Option<T>> {
    use std::sync::mpsc::RecvTimeoutError;
    match receiver.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        Ok(result) => result.map(Some),
        Err(RecvTimeoutError::Timeout) => Ok(None),
        Err(RecvTimeoutError::Disconnected) => {
            Err(std::io::Error::other("git pipe worker stopped"))
        }
    }
}

fn finish(output: &std::process::Output, token: &Token) -> Result<String, WorkerPrError> {
    let text = text_of(output, token);
    if output.status.success() {
        Ok(text)
    } else {
        Err(WorkerPrError::Git(explain_git_failure(&text)))
    }
}

/// The error of a git call ended after `limit` (no output: it could carry nothing useful and
/// is never shown with the token).
fn timed_out(limit: std::time::Duration) -> WorkerPrError {
    WorkerPrError::Git(format!(
        "git did not finish within {} seconds and was stopped; the forge may be unreachable or \
         not answering",
        limit.as_secs()
    ))
}

/// Starts git in its own process group, so a time limit ends its helpers too.
fn own_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// Process groups of the token-carrying git calls that run right now. Their own groups keep
/// the terminal's Ctrl+C away from them, so the process ends them itself (#2887).
#[cfg(unix)]
static RUNNING_GROUPS: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

#[cfg(unix)]
fn running_groups() -> std::sync::MutexGuard<'static, Vec<u32>> {
    RUNNING_GROUPS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Ends every running token-carrying git call with its helpers, for a process that is about to
/// be ended by a signal. While the returned guard lives, no git call starts or returns, so a
/// caller that exits with the guard held cannot be overtaken by the failure of a killed git.
#[cfg(unix)]
#[must_use = "git calls stay held back only while the guard lives"]
pub fn end_running_git() -> impl Drop {
    let groups = running_groups();
    for &pid in groups.iter() {
        end_group(pid);
    }
    groups
}

/// Starts git (see [`own_group`]) and records its group under the same lock, so
/// [`end_running_git`] misses none.
#[cfg(unix)]
fn spawn_group<C>(
    spawn: impl FnOnce() -> std::io::Result<C>,
    id: impl FnOnce(&C) -> Option<u32>,
) -> Result<(C, GitProcessGroup), WorkerPrError> {
    let mut groups = running_groups();
    let child = spawn().map_err(cannot_run_git)?;
    let pid = id(&child);
    groups.extend(pid);
    Ok((child, GitProcessGroup(pid)))
}

/// Ends the group when dropped, unless the call [`finished`](Self::finished).
#[cfg(unix)]
struct GitProcessGroup(Option<u32>);

#[cfg(unix)]
impl GitProcessGroup {
    fn finished(mut self) {
        if let Some(pid) = self.0.take() {
            running_groups().retain(|&other| other != pid);
        }
    }
}

#[cfg(unix)]
impl Drop for GitProcessGroup {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            let mut groups = running_groups();
            end_group(pid);
            groups.retain(|&other| other != pid);
        }
    }
}

/// Ends the process group led by `pid`.
#[cfg(unix)]
fn end_group(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        let _ = nix::sys::signal::killpg(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
}

/// Runs a local (token-free) command; its trimmed stdout.
///
/// # Errors
/// `Git` with git's error output.
pub async fn local_output(command: Command) -> Result<String, WorkerPrError> {
    let output = tokio::process::Command::from(command)
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| WorkerPrError::Git(format!("cannot run git: {e}")))?;
    local_result(&output)
}

/// [`local_output`] for blocking callers.
///
/// # Errors
/// As [`local_output`].
pub fn local_output_blocking(mut command: Command) -> Result<String, WorkerPrError> {
    let output = command
        .output()
        .map_err(|e| WorkerPrError::Git(format!("cannot run git: {e}")))?;
    local_result(&output)
}

fn local_result(output: &std::process::Output) -> Result<String, WorkerPrError> {
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        let text = String::from_utf8_lossy(&output.stderr);
        Err(WorkerPrError::Git(
            text.lines().next().unwrap_or("git failed").to_owned(),
        ))
    }
}

/// The commit `rev` names in the checkout `dir` (no token, no lazy fetch).
///
/// # Errors
/// `Git` when it does not name a commit.
pub async fn resolve_in(dir: &Path, rev: &str) -> Result<String, WorkerPrError> {
    let mut command = local_command(dir);
    command.args([
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{rev}^{{commit}}"),
    ]);
    local_output(command)
        .await
        .map_err(|_| WorkerPrError::Git(format!("`{rev}` is no commit in {}", dir.display())))
}

/// Fetches the file contents the commit `rev` of the partial clone `repo` lacks (#755), so the
/// checkout of a worktree needs no token: objects the clone's `rev-list` reports missing are
/// fetched by id through a [`Scratch`] directory. A complete clone needs nothing.
///
/// # Errors
/// `Git` when the listing or the fetch fails.
pub fn prefetch_missing(
    repo: &Path,
    rev: &str,
    url: &str,
    login: Credentials<'_>,
) -> Result<usize, WorkerPrError> {
    prefetch_listed(repo, &["--no-walk", rev], url, login)
}

/// Like [`prefetch_missing`] for the whole history of `revs`: every object reachable from them
/// that the partial clone `repo` lacks is fetched in one request, so the history can be bundled
/// for a worker machine without any lazy fetch there (#965).
///
/// # Errors
/// As [`prefetch_missing`].
pub fn prefetch_history(
    repo: &Path,
    revs: &[&str],
    url: &str,
    login: Credentials<'_>,
) -> Result<usize, WorkerPrError> {
    prefetch_listed(repo, revs, url, login)
}

fn prefetch_listed(
    repo: &Path,
    revs: &[&str],
    url: &str,
    login: Credentials<'_>,
) -> Result<usize, WorkerPrError> {
    let mut list = local_command(repo);
    list.args(["rev-list", "--objects", "--missing=print"])
        .args(revs);
    let listed = local_output_blocking(list)?;
    let missing: Vec<&str> = listed
        .lines()
        .filter_map(|l| l.strip_prefix('?'))
        .map(str::trim)
        .filter(|oid| !oid.is_empty() && oid.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect();
    if missing.is_empty() {
        return Ok(0);
    }
    let scratch = Scratch::new(url, Some(repo))?;
    let args: Vec<String> = [
        "-c",
        "fetch.negotiationAlgorithm=noop",
        "fetch",
        "--no-tags",
        "--quiet",
        "--no-write-fetch-head",
        "--recurse-submodules=no",
        "--stdin",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .chain([url.to_owned()])
    .collect();
    let command = scratch.command(&args, login)?;
    let input = format!("{}\n", missing.join("\n"));
    run_blocking(command, login.1, Some(&input))?;
    Ok(missing.len())
}

/// The branch heads of the address (`refs/heads/<name>` → SHA), read with the token through an
/// empty [`Scratch`] directory.
///
/// # Errors
/// `Git` when the listing fails.
pub fn remote_heads(
    url: &str,
    login: Credentials<'_>,
) -> Result<Vec<(String, String)>, WorkerPrError> {
    let scratch = Scratch::new(url, None)?;
    let args: Vec<String> = vec!["ls-remote".into(), "--heads".into(), url.to_owned()];
    let text = run_blocking(scratch.command(&args, login)?, login.1, None)?;
    Ok(text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(sha, name)| (name.trim().to_owned(), sha.trim().to_owned()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn askpass_host_is_the_host_and_an_explicit_port() {
        assert_eq!(askpass_host("https://Git.Example/a/b.git"), "git.example");
        assert_eq!(
            askpass_host("https://git.example:8443/a.git"),
            "git.example:8443"
        );
        assert_eq!(askpass_host("file:///tmp/x.git"), "");
        assert_eq!(askpass_host("nonsense"), "");
    }

    #[test]
    fn only_http_transports_carry_the_token() {
        assert!(allowed_protocol("https://g/a.git").is_ok());
        assert!(allowed_protocol("ext::sh -c evil").is_err());
        assert!(allowed_protocol("ssh://git@g/a.git").is_err());
    }

    #[test]
    fn the_hardened_command_switches_off_hooks_and_foreign_configuration() {
        let token = Token::new("hardening-test-token");
        let command = hardened(
            "https://git.example/a/b.git",
            ("bot", &token, Path::new("/usr/bin/true")),
        )
        .unwrap();
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        for wanted in [
            "http.lowSpeedLimit=1024",
            "http.lowSpeedTime=60",
            "core.hooksPath=/dev/null",
            "core.fsmonitor=false",
            "credential.helper=",
        ] {
            assert!(args.iter().any(|a| a == wanted), "{wanted} in {args:?}");
        }
        assert!(args.iter().all(|a| !a.contains("hardening-test-token")));
        let env: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        let get = |name: &str| {
            env.iter()
                .find(|(k, _)| k == name)
                .and_then(|(_, v)| v.clone())
        };
        assert_eq!(get("GIT_CONFIG_NOSYSTEM").as_deref(), Some("1"));
        assert_eq!(get("GIT_CONFIG_GLOBAL").as_deref(), Some("/dev/null"));
        assert_eq!(get("GIT_ALLOW_PROTOCOL").as_deref(), Some("https"));
        assert_eq!(get(ASKPASS_HOST_ENV).as_deref(), Some("git.example"));
    }

    /// Real git through the hardened command against a server that wants a login: git must ask
    /// the askpass helper for user and password (a hardening setting that stops it from asking
    /// breaks every clone, fetch and push of a private repo).
    #[cfg(unix)]
    #[test]
    fn real_git_asks_the_askpass_helper_through_the_hardened_command() {
        use std::io::{Read as _, Write as _};
        use std::os::unix::fs::PermissionsExt as _;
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
        let dir = tempfile::tempdir().unwrap();
        let (helper, log) = (dir.path().join("helper"), dir.path().join("log"));
        std::fs::write(
            &helper,
            format!("#!/bin/sh\necho \"$1\" >> '{}'\necho x\n", log.display()),
        )
        .unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        let token = Token::new("hardened-askpass-token");
        let mut command = hardened(
            &format!("http://127.0.0.1:{port}/r.git"),
            ("bot", &token, &helper),
        )
        .unwrap();
        command
            .args(["ls-remote", &format!("http://127.0.0.1:{port}/r.git")])
            .current_dir(dir.path());
        let out = command.output().unwrap();
        let asked = std::fs::read_to_string(&log).unwrap_or_default();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(
            asked.contains("Username for") && asked.contains("Password for"),
            "askpass helper not asked for user and password; git said: {said}"
        );
    }

    /// A forge that accepts the connection and then never answers: the call must end after the
    /// time limit with a readable error and no token, in both the async and the blocking form
    /// (#2792).
    fn hanging_forge() -> (
        String,
        tokio::sync::oneshot::Receiver<()>,
        std::thread::JoinHandle<std::io::Result<()>>,
    ) {
        use std::io::Read as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let (request_started, request_received) = tokio::sync::oneshot::channel();
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(err)
                        if err.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(err) => return Err(err),
                }
            };
            stream.set_nonblocking(false)?;
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
            let mut request = [0; 4096];
            let mut request_started = Some(request_started);
            loop {
                match stream.read(&mut request) {
                    Ok(0) => return Ok(()),
                    Ok(_) => {
                        if let Some(started) = request_started.take() {
                            let _ = started.send(());
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => return Ok(()),
                    Err(err) => return Err(err),
                }
            }
        });
        (
            format!("http://127.0.0.1:{port}/r.git"),
            request_received,
            server,
        )
    }

    fn assert_timed_out(result: Result<String, WorkerPrError>, started: std::time::Instant) {
        let elapsed = started.elapsed();
        let Err(WorkerPrError::Git(text)) = result else {
            panic!("expected a time-out, got {result:?}");
        };
        assert!(text.contains("did not finish within 2 seconds"), "{text}");
        assert!(!text.contains("hanging-forge-token"), "{text}");
        assert!(
            elapsed < std::time::Duration::from_secs(20),
            "took {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn a_hanging_forge_ends_the_async_call_after_the_time_limit() {
        let (url, _, server) = hanging_forge();
        let token = Token::new("hanging-forge-token");
        let scratch = Scratch::new(&url, None).unwrap();
        let args: Vec<String> = vec!["ls-remote".into(), "--heads".into(), url.clone()];
        let command = scratch
            .command(&args, ("bot", &token, &std::env::current_exe().unwrap()))
            .unwrap();
        let started = std::time::Instant::now();
        let result = run_within(command, &token, std::time::Duration::from_secs(2)).await;
        assert_timed_out(result, started);
        server
            .join()
            .unwrap()
            .expect("git helper must close its connection");
    }

    #[test]
    fn a_hanging_forge_ends_the_blocking_call_after_the_time_limit() {
        let (url, _, server) = hanging_forge();
        let token = Token::new("hanging-forge-token");
        let scratch = Scratch::new(&url, None).unwrap();
        let args: Vec<String> = vec!["fetch".into(), "--stdin".into(), url.clone()];
        let command = scratch
            .command(&args, ("bot", &token, &std::env::current_exe().unwrap()))
            .unwrap();
        let started = std::time::Instant::now();
        let result = run_blocking_within(
            command,
            &token,
            Some("0000000000000000000000000000000000000000\n"),
            std::time::Duration::from_secs(2),
        );
        assert_timed_out(result, started);
        server
            .join()
            .unwrap()
            .expect("git helper must close its connection");
    }

    #[tokio::test]
    async fn cancelling_the_async_call_closes_the_transport_connection() {
        let (url, request, server) = hanging_forge();
        let token = Token::new("hanging-forge-token");
        let scratch = Scratch::new(&url, None).unwrap();
        let args = ["ls-remote".into(), url];
        let command = scratch
            .command(&args, ("bot", &token, &std::env::current_exe().unwrap()))
            .unwrap();
        let task = tokio::spawn(async move { run(command, &token).await });
        tokio::time::timeout(std::time::Duration::from_secs(5), request)
            .await
            .unwrap()
            .unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        server
            .join()
            .unwrap()
            .expect("git helper must close its connection when the caller is cancelled");
    }

    #[test]
    fn blocking_call_reports_a_broken_stdin_even_if_the_child_succeeds() {
        #[cfg(windows)]
        let mut command = {
            let mut command = Command::new("cmd.exe");
            command.args(["/d", "/c", "exit", "0"]);
            command
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut command = Command::new("sh");
            command.args(["-c", "exit 0"]);
            command
        };
        command.stdin(Stdio::null());
        let token = Token::new("broken-pipe-token");
        let input = "x".repeat(4 * 1024 * 1024);
        let Err(WorkerPrError::Git(error)) = run_blocking_within(
            command,
            &token,
            Some(&input),
            std::time::Duration::from_secs(5),
        ) else {
            panic!("expected git stdin to fail even though the child exited with status 0");
        };
        assert!(error.starts_with("cannot run git:"), "{error}");
    }

    #[test]
    fn git_pipe_reports_a_read_failure_after_partial_output() {
        use std::io::Read as _;
        struct Broken;
        impl std::io::Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("read failed"))
            }
        }
        let pipe = std::io::Cursor::new(b"partial output").chain(Broken);
        assert_eq!(read_git_pipe(pipe).unwrap_err().to_string(), "read failed");
    }
}
