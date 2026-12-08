//! Starting and asking a `gitoodo worker-host` (#965): the dispatcher runs its workers under one,
//! and the app runs the user's own sessions under one too (#991), so both survive an update or a
//! restart of whoever started them. The host itself lives in the CLI (`worker_host.rs`); this is
//! the side that starts it, asks how its program is and ends it.
//!
//! macOS (#1933): a host runs as its own launchd job ([`launch_job`]), never as a child of its
//! starter. macOS judges a process's local-network access by the coalition it was born into; a
//! child stays in its starter's coalition, and once the starter ended (the app quit for an
//! update, the service restarted) the system finds no app for it and blocks every connection into
//! the local network of the host and all its programs ("No route to host" for git, python and
//! builds). A launchd job leads a coalition of its own, so the host and its programs keep their
//! access for as long as they run.

use crate::orchestration::dispatch::handover::{HostInfo, HostInfoLine, HostRequest, HostSpec};
use crate::service_rpc::{MAX_REQUEST, read_message, write_message};
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::BufReader;

/// How long the starter waits for a new host's first line.
const READY_WAIT: Duration = Duration::from_secs(20);

/// Asks the host at `socket` to end its program.
pub async fn kill(socket: PathBuf) {
    let work = async {
        let mut stream = crate::dispatcher_client::connect(&socket).await?;
        write_message(&mut stream, &HostRequest::Kill).await
    };
    let _ = tokio::time::timeout(Duration::from_secs(5), work).await;
}

/// The state of the host at `socket`; `None` when no host answers.
pub async fn info(socket: &Path) -> Option<HostInfo> {
    let work = async {
        let stream = crate::dispatcher_client::connect(socket).await.ok()?;
        let (read, mut write) = tokio::io::split(stream);
        write_message(&mut write, &HostRequest::Info).await.ok()?;
        let mut reader = BufReader::new(read);
        read_message::<HostInfo, _>(&mut reader, MAX_REQUEST)
            .await
            .ok()
            .flatten()
    };
    tokio::time::timeout(Duration::from_secs(5), work)
        .await
        .ok()
        .flatten()
}

/// Starts a host for `spec` with the `gitoodo` program `exe` and waits for its first line:
/// the host's process id and what it said.
///
/// # Errors
/// The host cannot be started or could not start the program.
pub fn launch(exe: &Path, spec: &HostSpec) -> Result<(u32, HostInfoLine), String> {
    #[cfg(target_os = "macos")]
    match launch_job(exe, spec) {
        Ok(started) => return Ok(started),
        // No launchd at hand (a sandboxed build): a child host as before.
        Err(JobError::NoJob(why)) => {
            tracing::info!(event = "worker_host.no_job", reason = %why, "worker host starts as a child");
        }
        Err(JobError::Failed(message)) => return Err(message),
    }
    launch_child(exe, spec)
}

/// [`launch`] as a child of this process.
fn launch_child(exe: &Path, spec: &HostSpec) -> Result<(u32, HostInfoLine), String> {
    use std::process::{Command, Stdio};
    let line = serde_json::to_vec(spec).map_err(|e| e.to_string())?;
    let spawn = |breakaway: bool| {
        let mut command = Command::new(exe);
        command
            .arg("worker-host")
            .env_remove(crate::service_rpc::PARENT_ENV)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        detach(&mut command, breakaway);
        command.spawn()
    };
    let mut child = match spawn(true) {
        Ok(child) => child,
        // A job that allows no breakaway: the host stays in it, and an update that ends the
        // job ends the worker; the next dispatcher resumes its session then.
        Err(_) if cfg!(windows) => spawn(false).map_err(|e| format!("worker host: {e}"))?,
        Err(e) => return Err(format!("worker host: {e}")),
    };
    let pid = child.id();
    let mut stdin = child.stdin.take().ok_or("worker host: no input")?;
    let written = stdin
        .write_all(&line)
        .and_then(|()| stdin.write_all(b"\n"))
        .and_then(|()| stdin.flush());
    drop(stdin);
    let stdout = child.stdout.take().ok_or("worker host: no output")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut first = String::new();
        let _ = std::io::BufReader::new(stdout).read_line(&mut first);
        let _ = tx.send(first);
    });
    // Reaps the host whenever it ends while this process still runs.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    written.map_err(|e| format!("worker host: {e}"))?;
    let first = rx
        .recv_timeout(READY_WAIT)
        .map_err(|_| "worker host did not start in time".to_owned())?;
    let ready: HostInfoLine = serde_json::from_str(first.trim())
        .map_err(|_| "worker host ended before it started the worker".to_owned())?;
    if !ready.ok {
        return Err(ready
            .error
            .unwrap_or_else(|| "worker host could not start the worker".into()));
    }
    Ok((pid, ready))
}

/// Why [`launch_job`] did not start the host.
#[cfg(target_os = "macos")]
enum JobError {
    /// No job could be made; a child host may start instead.
    NoJob(String),
    /// The job started and the host failed.
    Failed(String),
}

/// The launchd label of the host `host_id`.
#[must_use]
pub fn job_label(host_id: &str) -> String {
    format!("{}.host.{host_id}", crate::paths::IDENTIFIER)
}

/// The folder of the two pipes a host started by launchd talks through: beside its socket.
#[must_use]
pub fn io_dir(spec: &HostSpec) -> PathBuf {
    let parent = spec.socket.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!("{}.io", spec.host_id))
}

/// The pipe a launchd host reads its start command from (`in`) and answers on (`out`).
pub const IO_IN: &str = "in";
/// See [`IO_IN`].
pub const IO_OUT: &str = "out";

/// What a launchd host reads after the start command: the starter's environment, so the job
/// (which launchd starts with a bare one) runs its program as a child would.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct IoEnv {
    pub env: Vec<(String, String)>,
}

/// Whether macOS can keep a permission it grants `program`: only a program with a lasting
/// signature. A launchd job is its own responsible process, so macOS asks about each protected
/// folder it touches (an external disk, Documents) for the job's program itself. For a program
/// signed ad-hoc, as every `cargo build` is, the answer is filed under that one build and is gone
/// with the next, and a host that ended before the person answered gets none stored: the dialog
/// comes back again and again. Such a program runs its host as a child, under the grants of
/// whoever started it. `true` when `codesign` cannot tell, as before.
#[cfg(target_os = "macos")]
fn keeps_permissions(program: &Path) -> bool {
    match std::process::Command::new("/usr/bin/codesign")
        .args(["-d", "--verbose=2"])
        .arg(program)
        .stdin(std::process::Stdio::null())
        .output()
    {
        Ok(out) => lasting_signature(out.status.success(), &String::from_utf8_lossy(&out.stderr)),
        Err(_) => true,
    }
}

/// What `codesign -d --verbose=2` said (`ok`, its error output `text`) means for
/// [`keeps_permissions`]: signed, and not ad-hoc. An unsigned program fails the call.
#[must_use]
pub fn lasting_signature(ok: bool, text: &str) -> bool {
    ok && !text.lines().any(|line| line.trim() == "Signature=adhoc")
}

/// Starts the host as its own launchd job (#1933, see the module text): `gitoodo worker-host
/// --io <dir>` that reads its start command from a pipe in `dir` and answers on another. The
/// program is the service helper where the app ships one: it is the program that holds the
/// local-network permission, run from its copy for this build (`crate::host_program`) so an app
/// update never replaces the file a running host is. The job removes itself when the host ends.
#[cfg(target_os = "macos")]
fn launch_job(exe: &Path, spec: &HostSpec) -> Result<(u32, HostInfoLine), JobError> {
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    use std::process::{Command, Stdio};
    let program = crate::host_program::stable(&crate::cli_install::token_reading_cli(exe));
    if !keeps_permissions(&program) {
        return Err(JobError::NoJob(
            "the program is signed ad-hoc; macOS could not keep its permissions".into(),
        ));
    }
    let dir = io_dir(spec);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).map_err(|e| JobError::NoJob(format!("io folder: {e}")))?;
    let cleanup = Cleanup(dir.clone());
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    for name in [IO_IN, IO_OUT] {
        nix::unistd::mkfifo(&dir.join(name), nix::sys::stat::Mode::S_IRWXU)
            .map_err(|e| JobError::NoJob(format!("pipe: {e}")))?;
    }
    let label = job_label(&spec.host_id);
    let submitted = Command::new("/bin/launchctl")
        .args(["submit", "-l", &label, "--"])
        .arg(&program)
        .args(["worker-host", "--io"])
        .arg(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| JobError::NoJob(format!("launchctl: {e}")))?;
    if !submitted.success() {
        return Err(JobError::NoJob(format!("launchctl submit: {submitted}")));
    }
    let remove_job = || {
        let _ = Command::new("/bin/launchctl")
            .args(["remove", &label])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    };
    // The host opens its end once it runs; until then a writer that does not wait gets ENXIO.
    let deadline = std::time::Instant::now() + READY_WAIT;
    let mut input = loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
            .open(dir.join(IO_IN))
        {
            Ok(file) => break file,
            Err(_) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                remove_job();
                return Err(JobError::NoJob("worker host job did not start".into()));
            }
        }
    };
    let set_blocking = nix::fcntl::fcntl(
        &input,
        nix::fcntl::FcntlArg::F_SETFL(nix::fcntl::OFlag::empty()),
    );
    let mut payload = serde_json::to_vec(spec).map_err(|e| JobError::Failed(e.to_string()))?;
    payload.push(b'\n');
    let env = IoEnv {
        env: std::env::vars().collect(),
    };
    payload.extend(serde_json::to_vec(&env).map_err(|e| JobError::Failed(e.to_string()))?);
    payload.push(b'\n');
    let written = set_blocking
        .map_err(std::io::Error::from)
        .and_then(|_| input.write_all(&payload))
        .and_then(|()| input.flush());
    drop(input);
    if let Err(e) = written {
        remove_job();
        return Err(JobError::Failed(format!("worker host: {e}")));
    }
    let out = dir.join(IO_OUT);
    let (tx, rx) = std::sync::mpsc::channel();
    let reading = out.clone();
    std::thread::spawn(move || {
        let mut first = String::new();
        if let Ok(file) = std::fs::File::open(&reading) {
            let _ = std::io::BufReader::new(file).read_line(&mut first);
        }
        let _ = tx.send(first);
    });
    let Ok(first) = rx.recv_timeout(READY_WAIT) else {
        // Frees the reader that still waits for a writer.
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(nix::fcntl::OFlag::O_NONBLOCK.bits())
            .open(&out);
        remove_job();
        return Err(JobError::Failed("worker host did not start in time".into()));
    };
    drop(cleanup);
    let ready: HostInfoLine = serde_json::from_str(first.trim()).map_err(|_| {
        JobError::Failed("worker host ended before it started the worker".to_owned())
    })?;
    if !ready.ok {
        return Err(JobError::Failed(ready.error.unwrap_or_else(|| {
            "worker host could not start the worker".into()
        })));
    }
    let pid = ready
        .pid
        .ok_or_else(|| JobError::Failed("worker host: no process id".into()))?;
    Ok((pid, ready))
}

/// Removes the pipe folder when the start is over, whichever way it went.
#[cfg(target_os = "macos")]
struct Cleanup(PathBuf);

#[cfg(target_os = "macos")]
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Detaches the host from this process: its own process group on Unix (no hangup and no
/// process-group kill of the service reaches it), on Windows a new process group outside the
/// service's job (`CREATE_BREAKAWAY_FROM_JOB`) with no console window.
fn detach(command: &mut std::process::Command, breakaway: bool) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        let _ = breakaway;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let mut flags = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        if breakaway {
            flags |= CREATE_BREAKAWAY_FROM_JOB;
        }
        command.creation_flags(flags);
    }
}

#[cfg(test)]
mod tests {
    use super::lasting_signature;

    #[test]
    fn only_a_lasting_signature_keeps_permissions() {
        let adhoc = "Executable=/x/gitoodo\nCodeDirectory v=20400 flags=0x20002(adhoc,linker-signed)\nSignature=adhoc\nTeamIdentifier=not set\n";
        let team = "Executable=/x/gitoodo\nAuthority=Developer ID Application: X (ABCDE12345)\nTeamIdentifier=ABCDE12345\n";
        assert!(!lasting_signature(true, adhoc));
        assert!(lasting_signature(true, team));
        assert!(!lasting_signature(
            false,
            "/x/gitoodo: code object is not signed at all\n"
        ));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_cargo_build_is_signed_ad_hoc_and_a_system_program_is_not() {
        assert!(!super::keeps_permissions(&std::env::current_exe().unwrap()));
        assert!(super::keeps_permissions(std::path::Path::new("/bin/ls")));
    }
}
