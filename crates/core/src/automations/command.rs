//! Running a command of the user's own configuration with a restricted environment (#349,
//! #1142): the shell prechecks of automations and the repository's own version script.
//!
//! The command runs through the platform shell (`sh -c`, `cmd /C`) with stdin closed, only the
//! variables of [`SHELL_ENV_ALLOWLIST`] inherited (so no token of the service or the app reaches
//! it) plus the variables the caller names, a timeout after which it is killed, and a limit on
//! what is read from stdout and stderr each.

use super::prompt::SHELL_ENV_ALLOWLIST;
use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

/// How long a command may run and how much of each stream is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub timeout: Duration,
    /// Bytes read from stdout and from stderr each; more makes the run [`Ended::TooLong`].
    pub output_bytes: usize,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The command exited; `None` when a signal ended it.
    Exited(Option<i32>),
    /// Killed after [`Limits::timeout`].
    TimedOut,
    /// Killed because a stream went past [`Limits::output_bytes`].
    TooLong,
    /// The shell could not be started.
    NotStarted(String),
}

/// What a run produced: how it ended and what it wrote (each stream cut at the limit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub ended: Ended,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `command` in `cwd` with the allow-listed environment of this process plus `extra`.
pub async fn run(command: &str, cwd: &Path, extra: &[(&str, OsString)], limits: Limits) -> Output {
    run_with(command, cwd, extra, limits, |name| std::env::var_os(name)).await
}

/// [`run`] with the inherited values read through `inherit`, so a test can offer a token under
/// every name and see that only the allow-listed ones pass.
pub async fn run_with(
    command: &str,
    cwd: &Path,
    extra: &[(&str, OsString)],
    limits: Limits,
    inherit: impl Fn(&str) -> Option<OsString>,
) -> Output {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("cmd");
        c.args(["/C", command]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for name in SHELL_ENV_ALLOWLIST {
        if let Some(value) = inherit(name) {
            cmd.env(name, value);
        }
    }
    for (name, value) in extra {
        cmd.env(name, value);
    }
    if cwd.is_dir() {
        cmd.current_dir(cwd);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            return Output {
                ended: Ended::NotStarted(err.to_string()),
                stdout: Vec::new(),
                stderr: Vec::new(),
            };
        }
    };
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        return Output {
            ended: Ended::NotStarted("no output pipes".to_owned()),
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
    };
    let limit = limits.output_bytes;
    let work = async {
        // Read both streams together; one going past the limit ends the run at once, even
        // while the other stays open.
        let stdout = read_capped(out, limit);
        let stderr = read_capped(err, limit);
        tokio::pin!(stdout, stderr);
        let (mut got_out, mut got_err) = (None, None);
        while got_out.is_none() || got_err.is_none() {
            tokio::select! {
                read = &mut stdout, if got_out.is_none() => got_out = Some(read),
                read = &mut stderr, if got_err.is_none() => got_err = Some(read),
            }
            let over = |r: &Option<(Vec<u8>, bool)>| r.as_ref().is_some_and(|r| r.1);
            if over(&got_out) || over(&got_err) {
                let text = |r: Option<(Vec<u8>, bool)>| r.map(|r| r.0).unwrap_or_default();
                return (None, text(got_out), text(got_err));
            }
        }
        let text = |r: Option<(Vec<u8>, bool)>| r.map(|r| r.0).unwrap_or_default();
        let status = child.wait().await.ok();
        (Some(status), text(got_out), text(got_err))
    };
    match tokio::time::timeout(limits.timeout, work).await {
        Ok((Some(status), stdout, stderr)) => Output {
            ended: Ended::Exited(status.and_then(|s| s.code())),
            stdout,
            stderr,
        },
        Ok((None, stdout, stderr)) => {
            let _ = child.kill().await;
            Output {
                ended: Ended::TooLong,
                stdout,
                stderr,
            }
        }
        Err(_) => {
            let _ = child.kill().await;
            Output {
                ended: Ended::TimedOut,
                stdout: Vec::new(),
                stderr: Vec::new(),
            }
        }
    }
}

/// Reads `stream` up to `limit` bytes; `true` when it had more.
async fn read_capped(stream: impl AsyncRead + Unpin, limit: usize) -> (Vec<u8>, bool) {
    let mut buf = Vec::new();
    let cap = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
    let _ = stream.take(cap).read_to_end(&mut buf).await;
    let over = buf.len() > limit;
    buf.truncate(limit);
    (buf, over)
}
