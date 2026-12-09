//! `gitoodo worker-host` (#965): holds one worker's pseudo terminal apart from the dispatcher, so
//! an update of the dispatcher (or of the whole app) does not end the worker.
//!
//! The dispatcher starts the host detached from itself (its own process group on Unix, outside
//! the service's job on Windows) and hands it the start command on standard input; the worker's
//! capability is in its environment and therefore never on a command line or on disk. The host
//! starts the program, answers with one line on standard output and then serves the worker on a
//! private socket (`<state>/runs/<id>.sock`, 0600 in a 0700 folder; on Windows a named pipe only
//! this user may open):
//!
//! * `info`: version, process ids and whether the worker ended,
//! * `attach`: the dispatcher's attach frames (size, the current screen and output, input, exit),
//! * `kill`: ends the worker.
//!
//! The host ends after its worker ended and a dispatcher took the exit code. A worker that ends
//! with no dispatcher attached leaves its code in `<id>.exit` for the next one. A worker no
//! dispatcher attached to for [`handover::ORPHAN_SECS`] is ended (Gitoodo was removed or stays
//! off); the next dispatcher then resumes its session in the kept worktree.
//!
//! On Windows an autopilot worker's host joins its own kill-on-close job before opening ConPTY.
//! Its agent and descendants inherit the job, including detached processes. The host ends them
//! when the agent exits, before waiting for a dispatcher to take its exit code. The host owns
//! the only handle, so Windows also ends them when the host is forcibly terminated.
//!
//! Every autopilot start on Windows goes through such a host (#2999): issue workers on the main
//! host, automation sessions (supervised by the dispatcher, so they still end with it) and all
//! workers of a satellite. A host that cannot create or join its job starts no worker. The job
//! allows no breakaway. The one host without a job is the person's own session
//! ([`gitoodo_core::own_session::NEVER_ORPHAN`]): what they start there is theirs to keep.
//! Programs another system service starts on request (WMI, Task Scheduler, a Windows service)
//! are not the worker's descendants and no job holds them.
//!
//! On macOS a launchd job stands in front of the host (`worker-host --io <dir>`, #1933, see
//! `worker_host_client`): it reads the start command and its starter's environment from the pipe
//! `<dir>/in`, starts the host as its child with that environment, passes the host's line on
//! through `<dir>/out`, waits for the host and removes its job when the host ended. It leads the
//! coalition the host and its programs run in, so it stays as long as they do.

use crate::pty_host::{PtyWorker, SpawnSpec};
use gitoodo_core::dispatcher_rpc::Frame;
use gitoodo_core::orchestration::dispatch::handover::{
    self, HostInfo, HostInfoLine, HostRequest, HostSpec,
};
use gitoodo_core::service_rpc::{MAX_REQUEST, read_message, write_message};
use std::io::{BufRead as _, Write as _};
use std::path::Path;
use std::process::ExitCode;

// Starting, asking and ending a host is shared with the app's own sessions (#991).
pub use gitoodo_core::worker_host_client::{info, kill, launch};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};

/// The connection to a host: a Unix socket or a Windows named pipe.
pub type Stream = gitoodo_core::dispatcher_client::Stream;

/// Connects at once (inside a runtime): `PtyWorker::attach_host` is synchronous.
///
/// # Errors
/// Nothing listens at `socket`.
pub fn connect_now(socket: &Path) -> std::io::Result<Stream> {
    #[cfg(unix)]
    {
        let std = std::os::unix::net::UnixStream::connect(socket)?;
        std.set_nonblocking(true)?;
        tokio::net::UnixStream::from_std(std)
    }
    #[cfg(windows)]
    {
        tokio::net::windows::named_pipe::ClientOptions::new().open(socket)
    }
}

/// The host process (`gitoodo worker-host`); with `io` the launchd job in front of it
/// ([`front`]).
pub fn run(io: Option<std::path::PathBuf>) -> ExitCode {
    if let Some(dir) = io {
        // launchd names the job; it goes again when the host ended, also when none started.
        let label = std::env::var("XPC_SERVICE_NAME").ok();
        let code = front(&dir);
        // Waits for it: launchd ends what is left of the job's group once it exits.
        if let Some(label) = label.filter(|l| l.starts_with(gitoodo_core::paths::IDENTIFIER)) {
            let _ = std::process::Command::new("/bin/launchctl")
                .args(["remove", &label])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
        return code;
    }
    let mut first = String::new();
    if std::io::stdin().lock().read_line(&mut first).is_err() {
        return ExitCode::FAILURE;
    }
    let Ok(spec) = serde_json::from_str::<HostSpec>(first.trim()) else {
        say(&HostInfoLine {
            ok: false,
            pid: None,
            agent_pid: None,
            error: Some("worker host: unreadable start command".into()),
        });
        return ExitCode::FAILURE;
    };
    drop(first);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        say(&failed("worker host: no runtime"));
        return ExitCode::FAILURE;
    };
    #[cfg(windows)]
    let job = if spec.orphan_secs == gitoodo_core::own_session::NEVER_ORPHAN {
        // The person's own session also uses this host and can start persistent programs.
        None
    } else {
        match gitoodo_pipe_security::ChildJob::kill_on_close().and_then(|job| {
            job.assign_pid(std::process::id())?;
            Ok(job)
        }) {
            Ok(job) => Some(job),
            Err(error) => {
                say(&failed(&format!("worker host: Windows job: {error}")));
                return ExitCode::FAILURE;
            }
        }
    };
    let result = runtime.block_on(host(
        spec,
        #[cfg(windows)]
        job.as_ref(),
    ));
    #[cfg(windows)]
    if let Some(job) = job {
        drop(runtime);
        // Dropping the handle here would terminate this process too. Let the OS close it when
        // the host exits so the host can report its own exit code.
        std::mem::forget(job);
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            say(&failed(&message));
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn end_job_processes(job: &gitoodo_pipe_security::ChildJob, host_id: &str) -> bool {
    let members = job.end_other_processes();
    if matches!(&members, Ok(members) if members.is_empty()) {
        return true;
    }
    let _ = gitoodo_core::logging::init_service("worker-host");
    let mut done = true;
    match members {
        Ok(members) => {
            for (process_pid, result) in members {
                match result {
                    Ok(true) => tracing::info!(
                        event = "worker_host.job_process_cleanup",
                        host_id,
                        process_pid,
                        "terminated a process remaining after the worker ended"
                    ),
                    Ok(false) => {}
                    Err(error) => {
                        done = false;
                        tracing::warn!(
                            event = "worker_host.job_process_cleanup_failed",
                            host_id,
                            process_pid,
                            error = %error,
                            "Windows will terminate this job when the worker host exits"
                        );
                    }
                }
            }
        }
        Err(error) => {
            done = false;
            tracing::warn!(
                event = "worker_host.job_process_cleanup_failed",
                host_id,
                error = %error,
                "Windows will terminate this job when the worker host exits"
            );
        }
    }
    gitoodo_core::logging::flush();
    done
}

/// The launchd job in front of a host ([`run`] with a pipe folder): reads the start command
/// and the starter's environment from `<dir>/in`, starts the host as its child with that
/// environment, passes its line on to `<dir>/out` and waits for it. A job launchd starts again
/// after its host ended finds no pipes and ends.
fn front(dir: &Path) -> ExitCode {
    use gitoodo_core::worker_host_client::{IO_IN, IO_OUT, IoEnv};
    use std::process::{Command, Stdio};
    let Ok(input) = std::fs::File::open(dir.join(IO_IN)) else {
        return ExitCode::FAILURE;
    };
    let mut input = std::io::BufReader::new(input);
    let (mut spec, mut env) = (String::new(), String::new());
    if input.read_line(&mut spec).is_err() || input.read_line(&mut env).is_err() {
        return ExitCode::FAILURE;
    }
    drop(input);
    // The marker is set here too, so this job can still end the worker's processes when its
    // host died without doing so (#2779).
    #[cfg(target_os = "macos")]
    let reap = serde_json::from_str::<HostSpec>(spec.trim())
        .ok()
        .and_then(|mut parsed| {
            let scope = crate::worker_reap::scope(&mut parsed.env, &parsed.cwd)?;
            spec = serde_json::to_string(&parsed).ok()? + "\n";
            Some(scope)
        });
    let Ok(mut out) = std::fs::OpenOptions::new()
        .write(true)
        .open(dir.join(IO_OUT))
    else {
        return ExitCode::FAILURE;
    };
    let mut answer = |line: &HostInfoLine| {
        if let Ok(mut text) = serde_json::to_vec(line) {
            text.push(b'\n');
            let _ = out.write_all(&text);
            let _ = out.flush();
        }
    };
    let Ok(exe) = std::env::current_exe() else {
        answer(&failed("worker host: no program"));
        return ExitCode::FAILURE;
    };
    let mut command = Command::new(exe);
    command
        .arg("worker-host")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Ok(IoEnv { env }) = serde_json::from_str::<IoEnv>(env.trim()) {
        command.env_clear().envs(env);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // Its own group: ending the job leaves the host alone.
        command.process_group(0);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            answer(&failed(&format!("worker host: {e}")));
            return ExitCode::FAILURE;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin
            .write_all(spec.as_bytes())
            .and_then(|()| stdin.flush());
    }
    let mut first = String::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = std::io::BufReader::new(stdout).read_line(&mut first);
    }
    match serde_json::from_str::<HostInfoLine>(first.trim()) {
        Ok(line) => answer(&line),
        Err(_) => answer(&failed("worker host ended before it started the worker")),
    }
    drop(answer);
    match child.wait() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        _ => {
            #[cfg(target_os = "macos")]
            if let Some(scope) = reap {
                crate::worker_reap::reap(&scope, std::collections::HashSet::new());
            }
            ExitCode::FAILURE
        }
    }
}

fn failed(message: &str) -> HostInfoLine {
    HostInfoLine {
        ok: false,
        pid: None,
        agent_pid: None,
        error: Some(message.to_owned()),
    }
}

/// The one line on standard output (a closed pipe is ignored: nobody waits for it then).
fn say(line: &HostInfoLine) {
    if let Ok(mut text) = serde_json::to_vec(line) {
        text.push(b'\n');
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(&text);
        let _ = out.flush();
    }
}

/// What the connections share with the host's own loop.
struct State {
    worker: Arc<PtyWorker>,
    /// Dispatchers attached right now.
    attached: AtomicUsize,
    /// A dispatcher ended the worker and handles its end itself: no exit file, no waiting.
    killed: AtomicBool,
    /// An attach stream delivered the worker's exit.
    delivered: AtomicBool,
    /// Seconds (host clock) since a dispatcher was last attached.
    last_attached: AtomicU64,
    started: std::time::Instant,
}

impl State {
    fn now(&self) -> u64 {
        self.started.elapsed().as_secs()
    }
}

pub(crate) async fn host(
    spec: HostSpec,
    #[cfg(windows)] job: Option<&gitoodo_pipe_security::ChildJob>,
) -> Result<(), String> {
    if !handover::is_host_id(&spec.host_id) {
        return Err("worker host: bad host id".into());
    }
    #[cfg(windows)]
    let supervisor = spec
        .supervisor_pid
        .map(|pid| {
            gitoodo_pipe_security::ProcessWatch::open_older(pid)
                .filter(gitoodo_pipe_security::ProcessWatch::is_alive)
                .ok_or("worker host: satellite service already ended")
        })
        .transpose()?;
    let listener = listen(&spec.socket)?;
    let worker = PtyWorker::spawn(&SpawnSpec {
        program: spec.program.clone(),
        args: spec.args.clone(),
        cwd: spec.cwd.clone(),
        env: spec.env.clone(),
        clean_env: spec.clean_env,
        agent: spec.agent,
        transcript: spec.transcript.clone(),
    });
    let worker = match worker {
        Ok(worker) => Arc::new(worker),
        Err(message) => {
            remove_socket(&spec.socket);
            return Err(message);
        }
    };
    say(&HostInfoLine {
        ok: true,
        pid: Some(std::process::id()),
        agent_pid: worker.pid(),
        error: None,
    });
    let state = Arc::new(State {
        worker,
        attached: AtomicUsize::new(0),
        killed: AtomicBool::new(false),
        delivered: AtomicBool::new(false),
        last_attached: AtomicU64::new(0),
        started: std::time::Instant::now(),
    });
    let serving = tokio::spawn(accept(listener, Arc::clone(&state)));
    let result = watch(
        &spec,
        &state,
        #[cfg(windows)]
        job,
        #[cfg(windows)]
        supervisor.as_ref(),
    )
    .await;
    serving.abort();
    remove_socket(&spec.socket);
    result
}

/// Waits for the worker's end and a dispatcher that took it, or ends an orphaned worker.
async fn watch(
    spec: &HostSpec,
    state: &State,
    #[cfg(windows)] job: Option<&gitoodo_pipe_security::ChildJob>,
    #[cfg(windows)] supervisor: Option<&gitoodo_pipe_security::ProcessWatch>,
) -> Result<(), String> {
    // A hangup of a terminal the dispatcher once ran in is no reason to end the worker.
    #[cfg(unix)]
    let _hangup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup());
    let mut exit = state.worker.watch_exit();
    let mut orphaned = false;
    loop {
        tokio::select! {
            _ = exit.wait_for(Option::is_some) => break,
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
        #[cfg(windows)]
        if supervisor.is_some_and(|process| !process.is_alive()) {
            orphaned = true;
            break;
        }
        if state.attached.load(Ordering::Acquire) > 0 {
            state.last_attached.store(state.now(), Ordering::Release);
        } else if state
            .now()
            .saturating_sub(state.last_attached.load(Ordering::Acquire))
            >= spec.orphan_secs
        {
            // No dispatcher came back: end the worker; the next one resumes its session.
            orphaned = true;
            state.worker.kill();
            // The exit comes after the worker's scope was ended, which takes its own grace.
            let limit = crate::worker_scope::GRACE + Duration::from_secs(20);
            let _ = tokio::time::timeout(limit, exit.wait_for(Option::is_some)).await;
            break;
        }
    }
    let code = state.worker.exited().flatten();
    // For a dispatcher that is not attached right now (it is being updated).
    let killed = state.killed.load(Ordering::Acquire);
    if !orphaned && !killed && spec.supervisor_pid.is_none() {
        let _ = handover::write_exit(&spec.runs_dir, &spec.host_id, code);
    }
    #[cfg(windows)]
    if let Some(job) = job
        && !end_job_processes(job, &spec.host_id)
    {
        // The on-close limit is the fallback if individual termination was refused.
        return Ok(());
    }
    if orphaned {
        return Ok(());
    }
    let deadline = state.now() + handover::LINGER_SECS;
    while state.now() < deadline {
        #[cfg(windows)]
        if supervisor.is_some_and(|process| !process.is_alive()) {
            break;
        }
        let done = killed || state.delivered.load(Ordering::Acquire);
        if done && state.attached.load(Ordering::Acquire) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Ok(())
}

async fn serve_one<S>(stream: S, state: Arc<State>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let Ok(Some(request)) = read_message::<HostRequest, _>(&mut reader, MAX_REQUEST).await else {
        return;
    };
    match request {
        HostRequest::Info => {
            let exit = state.worker.exited();
            let info = HostInfo {
                version: gitoodo_core::version().to_owned(),
                pid: std::process::id(),
                agent_pid: state.worker.pid(),
                exited: exit.is_some(),
                code: exit.flatten(),
                live: if exit.is_some() {
                    None
                } else {
                    gitoodo_core::agent::live::terminal_state(&state.worker.terminal_signals())
                },
                silent_ms: Some(
                    crate::pty_host::mono_ms().saturating_sub(state.worker.last_output_ms()),
                ),
            };
            let _ = write_message(&mut write, &info).await;
        }
        HostRequest::Kill => {
            state.killed.store(true, Ordering::Release);
            state.worker.kill();
        }
        HostRequest::Attach => {
            state.attached.fetch_add(1, Ordering::AcqRel);
            let ms = crate::pty_host::mono_ms().saturating_sub(state.worker.last_output_ms());
            if write_message(&mut write, &Frame::Silent { ms })
                .await
                .is_err()
            {
                state.attached.fetch_sub(1, Ordering::AcqRel);
                return;
            }
            crate::control::pump(
                &state.worker,
                reader,
                write,
                "worker-host",
                true,
                true,
                || None,
            )
            .await;
            if state.worker.exited().is_some() {
                state.delivered.store(true, Ordering::Release);
            }
            state.last_attached.store(state.now(), Ordering::Release);
            state.attached.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

#[cfg(unix)]
type Listener = tokio::net::UnixListener;
#[cfg(windows)]
type Listener = (String, tokio::net::windows::named_pipe::NamedPipeServer);

#[cfg(unix)]
fn listen(socket: &Path) -> Result<Listener, String> {
    crate::control::listen(socket)
}

#[cfg(windows)]
fn listen(socket: &Path) -> Result<Listener, String> {
    let name = socket.to_string_lossy().into_owned();
    let first = gitoodo_pipe_security::create_private_pipe(&name, true)
        .map_err(|e| format!("pipe {name}: {e}"))?;
    Ok((name, first))
}

#[cfg(unix)]
async fn accept(listener: Listener, state: Arc<State>) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(serve_one(stream, Arc::clone(&state)));
    }
}

#[cfg(windows)]
async fn accept(listener: Listener, state: Arc<State>) {
    let (name, mut next) = listener;
    loop {
        if next.connect().await.is_err() {
            return;
        }
        let Ok(fresh) = gitoodo_pipe_security::create_private_pipe(&name, false) else {
            return;
        };
        let connected = std::mem::replace(&mut next, fresh);
        tokio::spawn(serve_one(connected, Arc::clone(&state)));
    }
}

fn remove_socket(socket: &Path) {
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(socket);
    }
    #[cfg(windows)]
    {
        let _ = socket;
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::pty_host::HostRef;

    fn host_spec(runs: &Path, id: &str, script: &str, orphan_secs: u64) -> HostSpec {
        HostSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            env: vec![("GITOODO_TEST".into(), "yes".into())],
            clean_env: false,
            agent: None,
            transcript: None,
            socket: handover::host_socket(runs, id),
            runs_dir: runs.to_path_buf(),
            host_id: id.into(),
            orphan_secs,
            supervisor_pid: None,
        }
    }

    async fn text_until(worker: &PtyWorker, needle: &str) -> String {
        let (mut bytes, mut rx) = worker.subscribe();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(&bytes).contains(needle)
            && tokio::time::Instant::now() < deadline
        {
            if let Ok(Ok(more)) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            {
                bytes.extend(more);
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The host runs in this test's process: a dispatcher attaches, drops away as at an update,
    /// and a second one attaches again and sees the output, typing and the exit code.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_dispatcher_reattaches_to_a_running_worker() {
        let runs = tempfile::tempdir().unwrap();
        let id = handover::new_host_id().unwrap();
        let spec = host_spec(
            runs.path(),
            &id,
            "echo first-$GITOODO_TEST; read line; echo got:$line; exit 5",
            600,
        );
        let socket = spec.socket.clone();
        let hosting = tokio::spawn(host(spec));
        let mut info = None;
        for _ in 0..100 {
            info = super::info(&socket).await;
            if info.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let info = info.unwrap();
        assert_eq!(info.exit(), None);
        let host_ref = HostRef {
            id: id.clone(),
            socket: socket.clone(),
            pid: None,
        };
        let first = PtyWorker::attach_host(host_ref.clone(), info.agent_pid, false).unwrap();
        assert!(text_until(&first, "first-yes").await.contains("first-yes"));
        drop(first);
        // The worker outlives the dispatcher that dropped away.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(super::info(&socket).await.unwrap().exit(), None);
        let second = PtyWorker::attach_host(host_ref, info.agent_pid, false).unwrap();
        // The current screen comes along: the screen is complete at once.
        assert!(text_until(&second, "first-yes").await.contains("first-yes"));
        second.write_input(b"ping\n").unwrap();
        assert!(text_until(&second, "got:ping").await.contains("got:ping"));
        let mut exit = second.watch_exit();
        tokio::time::timeout(Duration::from_secs(10), exit.wait_for(Option::is_some))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.exited(), Some(Some(5)));
        tokio::time::timeout(Duration::from_secs(10), hosting)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(!socket.exists());
    }

    /// A worker idle at its prompt stays silent for the hang watchdog across a dispatcher's
    /// restart (#1058): attaching again, and the screen the host redraws for it, are no sign of
    /// life; only the worker's next own output is.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reattach_keeps_the_workers_silence() {
        let runs = tempfile::tempdir().unwrap();
        let id = handover::new_host_id().unwrap();
        let spec = host_spec(
            runs.path(),
            &id,
            "echo idle-here; read line; echo woke",
            600,
        );
        let socket = spec.socket.clone();
        let _hosting = tokio::spawn(host(spec));
        let mut info = None;
        for _ in 0..100 {
            info = super::info(&socket).await;
            if info.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let info = info.unwrap();
        let host_ref = HostRef {
            id,
            socket,
            pid: None,
        };
        let first = PtyWorker::attach_host(host_ref.clone(), info.agent_pid, false).unwrap();
        let _ = text_until(&first, "idle-here").await;
        drop(first);
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let second = PtyWorker::attach_host(host_ref, info.agent_pid, false).unwrap();
        assert!(text_until(&second, "idle-here").await.contains("idle-here"));
        let silent = crate::pty_host::mono_ms().saturating_sub(second.last_output_ms());
        assert!(
            silent >= 1_400,
            "the attach started the clock over: {silent} ms"
        );
        second.write_input(b"x\n").unwrap();
        let _ = text_until(&second, "woke").await;
        let silent = crate::pty_host::mono_ms().saturating_sub(second.last_output_ms());
        assert!(silent < 1_000, "real output is a sign of life: {silent} ms");
    }

    /// The screen a viewer draws from `view`, at the size it says.
    fn drawn(view: &crate::pty_host::View) -> String {
        let mut screen = crate::screen::Screen::new(view.size.0, view.size.1);
        screen.process(&view.screen);
        screen.text()
    }

    /// The tiles that showed only scattered fragments after an app update: an agent that
    /// redraws only its status line for a long time pushes the screen it drew first out of the
    /// raw output tail. A dispatcher that attaches again, and every viewer of it, still gets
    /// the whole screen, at the terminal's size, and the redraws after it land in place.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reattached_dispatcher_shows_the_whole_screen_after_a_long_run() {
        let runs = tempfile::tempdir().unwrap();
        let id = handover::new_host_id().unwrap();
        // A first paint, then far more than the ring holds of status-line redraws in place.
        let script = r#"stty -echo; read line
printf '\033[1m> Fix the preview\033[m\r\n\r\n* Whisking... ( 0s)\r\n\r\n> \r\n\r\n'
awk 'BEGIN { for (i = 1; i <= 30000; i++) printf "\033[4A\033[16G%2ds\033[4B\r", i % 60 }'
printf '\033[2A> ready'
read line
printf '\033[2A\033[16Gxx'
read line"#;
        let spec = host_spec(runs.path(), &id, script, 600);
        let socket = spec.socket.clone();
        let _hosting = tokio::spawn(host(spec));
        let mut info = None;
        for _ in 0..100 {
            info = super::info(&socket).await;
            if info.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let info = info.unwrap();
        let host_ref = HostRef {
            id: id.clone(),
            socket: socket.clone(),
            pid: None,
        };
        let first = PtyWorker::attach_host(host_ref.clone(), info.agent_pid, false).unwrap();
        first.resize(70, 12);
        let mut size = first.watch_size();
        tokio::time::timeout(Duration::from_secs(10), size.wait_for(|s| *s == (70, 12)))
            .await
            .unwrap()
            .unwrap();
        first.write_input(b"go\n").unwrap();
        let _ = text_until(&first, "> ready").await;
        drop(first);
        tokio::time::sleep(Duration::from_millis(300)).await;

        // The raw tail the host keeps of that run draws fragments only.
        let mut ticks = Vec::new();
        for i in 1..=30_000 {
            ticks.extend(format!("\x1b[4A\x1b[16G{:>2}s\x1b[4B\r", i % 60).into_bytes());
        }
        assert!(ticks.len() > crate::pty_host::RING_BYTES);
        let mut tail = crate::screen::Screen::new(70, 12);
        tail.process(&ticks[ticks.len() - crate::pty_host::RING_BYTES..]);
        tail.process(b"\x1b[2A> ready");
        assert!(!tail.text().contains("Fix the preview"), "{}", tail.text());

        let second = PtyWorker::attach_host(host_ref, info.agent_pid, false).unwrap();
        let _ = text_until(&second, "> ready").await;
        assert_eq!(*second.watch_size().borrow(), (70, 12));
        let view = second.view();
        assert_eq!(view.size, (70, 12));
        let text = drawn(&view);
        assert!(text.contains("> Fix the preview"), "{text}");
        assert!(text.contains("* Whisking... ( 0s)"), "{text}");
        assert!(text.contains("> ready"), "{text}");
        // A viewer of the new dispatcher goes on from that screen with the live redraws.
        let mut viewer = crate::screen::Screen::new(view.size.0, view.size.1);
        viewer.process(&view.screen);
        let mut live = view.live;
        second.write_input(b"go\n").unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !viewer.text().contains("(xxs)") && tokio::time::Instant::now() < deadline {
            if let Ok(Ok(crate::pty_host::Chunk::Output(more))) =
                tokio::time::timeout(Duration::from_millis(200), live.recv()).await
            {
                viewer.process(&more);
            }
        }
        assert!(
            viewer.text().contains("* Whisking... (xxs)"),
            "{}",
            viewer.text()
        );
        assert!(
            viewer.text().contains("> Fix the preview"),
            "{}",
            viewer.text()
        );
        second.kill();
    }

    /// #1566: a host that goes away without the worker's exit (it crashed or was killed) is
    /// told apart from a worker that ended: only then is the run resumed after a lost host.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_host_that_goes_away_without_an_exit_counts_as_lost() {
        let runs = tempfile::tempdir().unwrap();
        for (exit, lost) in [(true, false), (false, true)] {
            let id = handover::new_host_id().unwrap();
            let socket = handover::host_socket(runs.path(), &id);
            let listener = crate::control::listen(&socket).unwrap();
            let fake = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let (read, mut write) = tokio::io::split(stream);
                let mut reader = BufReader::new(read);
                let request = read_message::<HostRequest, _>(&mut reader, MAX_REQUEST).await;
                assert!(matches!(request, Ok(Some(HostRequest::Attach))));
                write_message(&mut write, &Frame::Silent { ms: 0 })
                    .await
                    .unwrap();
                if exit {
                    write_message(&mut write, &Frame::Exit { code: Some(0) })
                        .await
                        .unwrap();
                }
            });
            let host_ref = HostRef {
                id,
                socket,
                pid: None,
            };
            let worker = PtyWorker::attach_host(host_ref, None, false).unwrap();
            let mut ended = worker.watch_exit();
            tokio::time::timeout(Duration::from_secs(10), ended.wait_for(Option::is_some))
                .await
                .unwrap()
                .unwrap();
            fake.await.unwrap();
            assert_eq!(worker.host_lost(), lost, "exit frame sent: {exit}");
        }
    }

    /// A worker that ends while no dispatcher is attached leaves its code for the next one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_worker_that_ends_during_the_update_leaves_its_exit_code() {
        let runs = tempfile::tempdir().unwrap();
        let id = handover::new_host_id().unwrap();
        let spec = host_spec(runs.path(), &id, "exit 7", 600);
        let socket = spec.socket.clone();
        let _hosting = tokio::spawn(host(spec));
        let mut code = None;
        for _ in 0..200 {
            code = handover::read_exit(runs.path(), &id);
            if code.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(code, Some(Some(7)));
        assert_eq!(super::info(&socket).await.unwrap().exit(), Some(Some(7)));
    }

    /// No dispatcher for the orphan time: the host ends the worker and leaves no exit code, so
    /// the next dispatcher resumes the session instead of taking it as finished.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_orphaned_worker_is_ended_without_an_exit_code() {
        let runs = tempfile::tempdir().unwrap();
        let id = handover::new_host_id().unwrap();
        let spec = host_spec(runs.path(), &id, "sleep 60", 1);
        tokio::time::timeout(Duration::from_secs(20), host(spec))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(handover::read_exit(runs.path(), &id), None);
    }
}

/// The reattach of [`tests`] on Windows (#1404): the host serves its worker on a named pipe and
/// the worker runs in a ConPTY, so a dispatcher that comes back after an update (or the app's
/// restart) must find the worker there as on Unix.
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::pty_host::HostRef;

    async fn text_until(worker: &PtyWorker, needle: &str) -> String {
        let (mut bytes, mut rx) = worker.subscribe();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while !String::from_utf8_lossy(&bytes).contains(needle)
            && tokio::time::Instant::now() < deadline
        {
            if let Ok(Ok(more)) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            {
                bytes.extend(more);
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_dispatcher_reattaches_to_a_running_worker_on_a_named_pipe() {
        let runs = tempfile::tempdir().unwrap();
        let id = handover::new_host_id().unwrap();
        let socket = handover::host_socket(runs.path(), &id);
        assert!(
            socket
                .to_string_lossy()
                .starts_with(r"\\.\pipe\gitoodo-worker-")
        );
        let spec = HostSpec {
            program: "cmd.exe".into(),
            args: vec![
                "/v:on".into(),
                "/c".into(),
                "echo first-%GITOODO_TEST%& set /p line=& echo got:!line!& exit 5".into(),
            ],
            cwd: std::env::temp_dir(),
            env: vec![("GITOODO_TEST".into(), "yes".into())],
            clean_env: false,
            agent: None,
            transcript: None,
            socket: socket.clone(),
            runs_dir: runs.path().to_path_buf(),
            host_id: id.clone(),
            orphan_secs: 600,
            supervisor_pid: None,
        };
        let hosting = tokio::spawn(host(spec, None));
        let mut info = None;
        for _ in 0..200 {
            info = super::info(&socket).await;
            if info.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let info = info.unwrap();
        assert_eq!(info.exit(), None);
        let host_ref = HostRef {
            id: id.clone(),
            socket: socket.clone(),
            pid: None,
        };
        let first = PtyWorker::attach_host(host_ref.clone(), info.agent_pid, false).unwrap();
        assert!(text_until(&first, "first-yes").await.contains("first-yes"));
        drop(first);
        // The worker outlives the dispatcher that dropped away.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(super::info(&socket).await.unwrap().exit(), None);
        let second = PtyWorker::attach_host(host_ref, info.agent_pid, false).unwrap();
        assert!(text_until(&second, "first-yes").await.contains("first-yes"));
        // Enter in a ConPTY is a carriage return.
        second.write_input(b"ping\r").unwrap();
        assert!(text_until(&second, "got:ping").await.contains("got:ping"));
        let mut exit = second.watch_exit();
        tokio::time::timeout(Duration::from_secs(15), exit.wait_for(Option::is_some))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.exited(), Some(Some(5)));
        tokio::time::timeout(Duration::from_secs(15), hosting)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        // The pipe ends with its host: nobody answers there any more.
        assert!(super::info(&socket).await.is_none());
    }
}
