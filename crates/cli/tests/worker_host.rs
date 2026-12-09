//! A worker outlives the connection of the dispatcher that started it (#965): the real
//! `gitoodo worker-host` program runs a real agent process in its terminal (a PTY on macOS and
//! Linux, ConPTY on Windows), a first dispatcher attaches over the host's socket (named pipe on
//! Windows) and goes away, a second one attaches, sees the output, types into the worker and gets
//! its exit code.
//!
//! Everything runs in temporary folders; nothing here touches an installed Gitoodo.

#![expect(clippy::unwrap_used, reason = "test helper, a panic is the failure")]

use gitoodo_core::dispatcher_rpc::{Frame, decode_hex, encode_hex};
use gitoodo_core::orchestration::dispatch::handover::{self, HostInfo, HostInfoLine, HostSpec};
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
type Conn = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Conn = std::fs::File;

#[cfg(unix)]
fn connect(socket: &Path) -> Conn {
    let stream = Conn::connect(socket).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
}

/// A named pipe opens like a file; while the host is between two instances it is busy for a
/// moment.
#[cfg(windows)]
fn connect(socket: &Path) -> Conn {
    let start = Instant::now();
    loop {
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(socket);
        if opened.is_ok() || start.elapsed() > Duration::from_secs(10) {
            return opened.unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The agent: prints a line, reads one, prints it back and exits with 4. Enter as the terminal
/// sends it.
#[cfg(unix)]
fn agent() -> (String, Vec<String>, &'static [u8]) {
    (
        "sh".into(),
        vec![
            "-c".into(),
            "echo before-update; read line; echo got:$line; exit 4".into(),
        ],
        b"ping\r",
    )
}

#[cfg(windows)]
fn agent() -> (String, Vec<String>, &'static [u8]) {
    (
        "cmd.exe".into(),
        vec![
            "/v:on".into(),
            "/c".into(),
            "echo before-update& set /p line=& echo got:!line!& exit /b 4".into(),
        ],
        b"ping\r",
    )
}

fn send(stream: &mut Conn, value: &serde_json::Value) {
    let mut line = serde_json::to_vec(value).unwrap();
    line.push(b'\n');
    stream.write_all(&line).unwrap();
}

fn info(socket: &Path) -> HostInfo {
    let mut stream = connect(socket);
    send(&mut stream, &serde_json::json!({ "op": "info" }));
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

/// Reads frames until `until` holds for the output so far or the worker ends; returns the
/// output and the exit frame's code (when it came).
fn read_frames(
    reader: &mut BufReader<Conn>,
    until: impl Fn(&str) -> bool,
) -> (String, Option<Option<u32>>) {
    let mut output = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap() == 0 {
            return (String::from_utf8_lossy(&output).into_owned(), None);
        }
        match serde_json::from_str::<Frame>(&line).unwrap() {
            Frame::Output { hex } => output.extend(decode_hex(&hex).unwrap()),
            Frame::Exit { code } => {
                return (String::from_utf8_lossy(&output).into_owned(), Some(code));
            }
            _ => {}
        }
        let text = String::from_utf8_lossy(&output);
        if until(&text) {
            return (text.into_owned(), None);
        }
    }
}

#[test]
fn a_real_worker_survives_its_dispatcher_and_is_taken_over() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("runs");
    std::fs::create_dir(&runs).unwrap();
    let id = handover::new_host_id().unwrap();
    let socket = handover::host_socket(&runs, &id);
    let (program, args, enter) = agent();
    let spec = HostSpec {
        program,
        args,
        cwd: dir.path().to_path_buf(),
        env: Vec::new(),
        clean_env: false,
        agent: None,
        transcript: None,
        socket: socket.clone(),
        runs_dir: runs.clone(),
        host_id: id.clone(),
        orphan_secs: 600,
        supervisor_pid: None,
    };
    let (mut host, ready) = start_host(&spec);
    let agent_pid = ready.agent_pid.unwrap();
    assert_eq!(info(&socket).agent_pid, Some(agent_pid));
    assert!(!info(&socket).exited);

    // The first dispatcher sees the output and goes away (its update).
    let mut first = connect(&socket);
    send(&mut first, &serde_json::json!({ "op": "attach" }));
    let (text, ended) = read_frames(&mut BufReader::new(first.try_clone().unwrap()), |t| {
        t.contains("before-update")
    });
    assert!(text.contains("before-update"), "{text}");
    assert_eq!(ended, None);
    drop(first);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !info(&socket).exited,
        "the worker must outlive its dispatcher"
    );

    // The next dispatcher re-attaches: the backlog, then typing, then the exit code.
    let mut second = connect(&socket);
    send(&mut second, &serde_json::json!({ "op": "attach" }));
    let mut reader = BufReader::new(second.try_clone().unwrap());
    let (text, _) = read_frames(&mut reader, |t| t.contains("before-update"));
    assert!(
        text.contains("before-update"),
        "backlog after re-attach: {text}"
    );
    send(
        &mut second,
        &serde_json::to_value(Frame::Input {
            hex: encode_hex(enter),
        })
        .unwrap(),
    );
    let (text, ended) = read_frames(&mut reader, |_| false);
    assert!(text.contains("got:ping"), "{text}");
    assert_eq!(ended, Some(Some(4)));
    drop(reader);
    drop(second);

    // Its end delivered, the host leaves the code for a dispatcher that missed it, goes and
    // takes its socket with it.
    let start = Instant::now();
    let status = loop {
        if let Some(status) = host.try_wait().unwrap() {
            break status;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "host did not end"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(status.success());
    // (A named pipe has no file to look at; opening it would only connect.)
    #[cfg(unix)]
    assert!(!socket.exists());
    assert_eq!(handover::read_exit(&runs, &id), Some(Some(4)));
}

fn start_host(spec: &HostSpec) -> (std::process::Child, HostInfoLine) {
    let mut host = Command::new(env!("CARGO_BIN_EXE_gitoodo"))
        .arg("worker-host")
        .env("HOME", &spec.cwd)
        .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
        .env("GITOODO_CONFIG_DIR", spec.cwd.join("config"))
        .env("GITOODO_LOG_DIR", spec.cwd.join("logs"))
        .env("GITOODO_LOG", "info")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = host.stdin.take().unwrap();
    send_line(&mut stdin, spec);
    drop(stdin);
    let mut ready = String::new();
    BufReader::new(host.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    let ready: HostInfoLine = serde_json::from_str(&ready).unwrap();
    assert!(ready.ok, "{ready:?}");
    (host, ready)
}

#[cfg(windows)]
#[test]
fn worker_host_exit_ends_a_detached_process() {
    let dir = tempfile::tempdir().unwrap();
    let host_id = handover::new_host_id().unwrap();
    let socket = handover::host_socket(dir.path(), &host_id);
    let spec = HostSpec {
        program: std::env::current_exe().unwrap().display().to_string(),
        args: fixture_args().into_iter().map(String::from).collect(),
        cwd: dir.path().into(),
        env: vec![fixture_env(dir.path())],
        clean_env: false,
        agent: None,
        transcript: None,
        socket: socket.clone(),
        runs_dir: dir.path().into(),
        host_id,
        orphan_secs: 30,
        supervisor_pid: None,
    };
    let (host, _) = start_host(&spec);
    let _host = TestProcess(host);
    let pids = wait_for_detached_pids(dir.path());
    std::fs::write(dir.path().join("agent.exit"), "").unwrap();

    // No dispatcher reattaches to take the exit. The host can still serve the next
    // dispatcher while the job's remaining processes must already have ended.
    assert_job_cleanup(dir.path(), &pids);
    assert!(info(&socket).exited);
}

/// #2999: a supervised host (an automation session) ends the worker and everything it detached
/// when its supervisor ends.
#[cfg(windows)]
#[test]
fn a_supervised_hosts_end_of_supervisor_ends_detached_processes() {
    let dir = tempfile::tempdir().unwrap();
    let host_id = handover::new_host_id().unwrap();
    let mut supervisor = TestProcess(
        Command::new("ping.exe")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let spec = HostSpec {
        program: std::env::current_exe().unwrap().display().to_string(),
        args: fixture_args().into_iter().map(String::from).collect(),
        cwd: dir.path().into(),
        env: vec![fixture_env(dir.path())],
        clean_env: false,
        agent: None,
        transcript: None,
        socket: handover::host_socket(dir.path(), &host_id),
        runs_dir: dir.path().into(),
        host_id,
        orphan_secs: 600,
        supervisor_pid: Some(supervisor.0.id()),
    };
    let (host, ready) = start_host(&spec);
    let _host = TestProcess(host);
    let mut pids = wait_for_detached_pids(dir.path());
    pids.extend(ready.agent_pid);
    supervisor.0.kill().unwrap();
    assert_job_cleanup(dir.path(), &pids);
}

#[cfg(windows)]
struct TestProcess(std::process::Child);

#[cfg(windows)]
impl Drop for TestProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
#[test]
fn windows_satellite_ends_a_detached_worker_process() {
    use gitoodo_core::dispatcher_rpc::{Reply, Request, satellite_pipe_name};

    let dir = tempfile::tempdir().unwrap();
    let name = handover::new_host_id().unwrap();
    let worktree = dir.path().join("worktree");
    std::fs::create_dir(&worktree).unwrap();
    let _satellite = TestProcess(
        Command::new(env!("CARGO_BIN_EXE_gitoodo"))
            .arg("satellite")
            .env("USERNAME", &name)
            .env("GITOODO_STATE_DIR", dir.path().join("state"))
            .env("GITOODO_CONFIG_DIR", dir.path().join("config"))
            .env("GITOODO_LOG_DIR", worktree.join("logs"))
            .env("GITOODO_LOG", "info")
            .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
            .env("GITOODO_TEST_DISK", "102400/204800")
            .env("GITOODO_TEST_NO_AGENT_UPDATES", "1")
            .env(gitoodo_core::keep_awake::TEST_OFF_ENV, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let mut pipe = BufReader::new(connect(Path::new(&satellite_pipe_name(&name))));
    let request = Request::Spawn {
        issue: "a/o/r#1".into(),
        worker: "gitoodo-1".into(),
        program: std::env::current_exe().unwrap().display().to_string(),
        args: fixture_args().into_iter().map(String::from).collect(),
        cwd: worktree.display().to_string(),
        env: vec![fixture_env(&worktree)],
        assignment: None,
        prepare: None,
        agent: None,
        run_id: None,
        sub_agents: None,
        owner: None,
        resume: None,
    };
    send(pipe.get_mut(), &serde_json::to_value(request).unwrap());
    let mut line = String::new();
    pipe.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Reply>(&line).unwrap(), Reply::Ok);

    let pids = wait_for_detached_pids(&worktree);
    std::fs::write(worktree.join("agent.exit"), "").unwrap();
    assert_job_cleanup(&worktree, &pids);
}

/// The ids of the fixture's detached helpers, each seen running.
#[cfg(windows)]
fn wait_for_detached_pids(dir: &Path) -> Vec<u32> {
    let started = Instant::now();
    let read = |kind: &str| {
        std::fs::read_to_string(dir.join(format!("{kind}.pid")))
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
    };
    let pids: Vec<u32> = loop {
        let breakaway = read("breakaway");
        if let (Some(detached), Some(start_b)) = (read("detached"), read("start_b"))
            && (breakaway.is_some() || dir.join("breakaway.refused").is_file())
        {
            break [detached, start_b].into_iter().chain(breakaway).collect();
        }
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "detached children did not start"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    for &pid in &pids {
        assert!(
            process_is_running(pid),
            "detached child {pid} already ended"
        );
    }
    pids
}

#[cfg(windows)]
fn assert_job_cleanup(dir: &Path, pids: &[u32]) {
    let stopping = Instant::now();
    loop {
        let log = std::fs::read_to_string(dir.join("logs/worker-host.jsonl")).unwrap_or_default();
        let logged: Vec<_> = log
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"] == "worker_host.job_process_cleanup")
            .filter_map(|event| event["ctx"]["process_pid"].as_u64())
            .collect();
        let left: Vec<_> = pids
            .iter()
            .filter(|&&pid| process_is_running(pid) || !logged.contains(&u64::from(pid)))
            .collect();
        if left.is_empty() {
            return;
        }
        assert!(
            stopping.elapsed() < Duration::from_secs(10),
            "detached children {left:?} still run or were not logged"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
fn process_is_running(pid: u32) -> bool {
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!(
            "if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ exit 0 }} else {{ exit 1 }}"
        ))
        .output()
        .unwrap();
    assert!(output.stderr.is_empty(), "{output:?}");
    assert!(
        matches!(output.status.code(), Some(0 | 1)),
        "checking process {pid}: {output:?}"
    );
    output.status.success()
}

#[cfg(windows)]
fn fixture_args() -> [&'static str; 4] {
    ["--ignored", "--exact", "worker_job_fixture", "--nocapture"]
}

#[cfg(windows)]
fn fixture_env(dir: &Path) -> (String, String) {
    (
        "GITOODO_TEST_WORKER_JOB_DIR".into(),
        dir.display().to_string(),
    )
}

#[cfg(windows)]
#[test]
#[ignore = "subprocess fixture for worker_host_exit_ends_a_detached_process"]
#[expect(
    clippy::zombie_processes,
    reason = "the helpers must outlive the fixture agent so the Windows job can end them"
)]
fn worker_job_fixture() {
    use std::os::windows::process::CommandExt as _;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

    let Some(dir) = std::env::var_os("GITOODO_TEST_WORKER_JOB_DIR").map(std::path::PathBuf::from)
    else {
        return;
    };
    // All fixture processes have a deadline so a failed assertion cannot leave them behind.
    let started = Instant::now();
    let helper = std::env::var("GITOODO_TEST_DETACHED_CHILD").ok();
    if let Some(kind) = &helper {
        std::fs::write(
            dir.join(format!("{kind}.pid")),
            std::process::id().to_string(),
        )
        .unwrap();
    } else {
        let exe = std::env::current_exe().unwrap();
        let start = |mut command: Command, kind: &str| {
            command
                .env("GITOODO_TEST_DETACHED_CHILD", kind)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        };
        let fixture = |flags: u32| {
            let mut command = Command::new(&exe);
            command.args(fixture_args()).creation_flags(flags);
            command
        };
        start(fixture(DETACHED_PROCESS), "detached").unwrap();
        // `start /b`; the empty argument is the window title it expects first.
        let mut shell = Command::new("cmd.exe");
        shell
            .args(["/c", "start", "", "/b"])
            .arg(&exe)
            .args(fixture_args());
        start(shell, "start_b").unwrap();
        // The job allows no breakaway: Windows may refuse the start, or keep the child inside.
        if let Err(error) = start(
            fixture(DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB),
            "breakaway",
        ) {
            std::fs::write(dir.join("breakaway.refused"), error.to_string()).unwrap();
        }
    }
    while started.elapsed() < Duration::from_secs(45)
        && dir.is_dir()
        && (helper.is_some() || !dir.join("agent.exit").is_file())
    {
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(unix)]
#[test]
fn acp_terminal_accepts_a_follow_up_before_the_first_turn_finishes() {
    use gitoodo_core::agent::worker::gemini_args;
    use gitoodo_core::orchestration::config::WorkerPermissions;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("gemini");
    // Hold the first turn until the terminal sends a cancellation. Echo the second
    // prompt in an ACP text event to distinguish delivery from PTY keyboard echo. Its help lists
    // `--acp` (Gemini CLI 0.33.0 on), so the host starts it with that switch.
    std::fs::write(&program, r#"#!/bin/sh
set -eu
if [ "$1" = "--help" ]; then
  echo 'Options:'
  echo '      --acp               Starts the agent in ACP mode               [boolean]'
  echo '      --experimental-acp  Starts the agent in ACP mode (deprecated, use --acp instead)'
  exit 0
fi
test "$1" = "--acp"
read -r init
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
read -r new
echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"same"}}'
read -r first
echo '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"first turn running"}}}}'
read -r cancel
case "$cancel" in *session/cancel*) ;; *) exit 2 ;; esac
echo '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"cancelled"}}'
read -r second
case "$second" in *follow-up*) ;; *) exit 3 ;; esac
echo '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"follow-up received by agent"}}}}'
echo '{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}'
"#).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let host_id = handover::new_host_id().unwrap();
    let socket = handover::host_socket(dir.path(), &host_id);
    let spec = HostSpec {
        program: program.display().to_string(),
        args: gemini_args(
            None,
            "first",
            WorkerPermissions::Unattended,
            None,
            true,
            None,
        ),
        cwd: dir.path().into(),
        env: vec![],
        clean_env: true,
        agent: None,
        transcript: None,
        socket: socket.clone(),
        runs_dir: dir.path().into(),
        host_id,
        orphan_secs: 15,
        supervisor_pid: None,
    };
    let (mut host, _) = start_host(&spec);
    let mut conn = connect(&socket);
    send(&mut conn, &serde_json::json!({"op":"attach"}));
    let mut reader = BufReader::new(conn.try_clone().unwrap());
    let (first, _) = read_frames(&mut reader, |s| s.contains("first turn running"));
    assert!(first.contains("first turn running"), "{first}");
    send(
        &mut conn,
        &serde_json::to_value(Frame::Input {
            hex: encode_hex(b"follow-up\r/interrupt\r"),
        })
        .unwrap(),
    );
    let (text, exit) = read_frames(&mut reader, |_| false);
    assert!(text.contains("follow-up received by agent"), "{text}");
    assert_eq!(exit, Some(Some(0)));
    assert!(host.wait().unwrap().success());
}

/// The agent refuses the first prompt for its sign-in (ACP's `auth_required`): the worker says
/// it waits for the sign-in (`waits=1`) and stays open; Enter tries the same prompt again in the
/// same session, which now runs and finishes.
#[cfg(unix)]
#[test]
fn acp_terminal_waits_for_the_sign_in_and_goes_on() {
    use gitoodo_core::agent::worker::gemini_args;
    use gitoodo_core::orchestration::config::WorkerPermissions;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("gemini");
    std::fs::write(&program, r#"#!/bin/sh
set -eu
read -r init
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
read -r new
echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"same"}}'
read -r first
echo '{"jsonrpc":"2.0","id":3,"error":{"code":-32000,"message":"Authentication required"}}'
read -r again
case "$again" in *'"id":4'*first*) ;; *) exit 3 ;; esac
echo '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"signed in and working"}}}}'
echo '{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}'
"#).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let host_id = handover::new_host_id().unwrap();
    let socket = handover::host_socket(dir.path(), &host_id);
    let spec = HostSpec {
        program: program.display().to_string(),
        args: gemini_args(
            None,
            "first",
            WorkerPermissions::Unattended,
            None,
            true,
            None,
        ),
        cwd: dir.path().into(),
        env: vec![],
        clean_env: true,
        agent: None,
        transcript: None,
        socket: socket.clone(),
        runs_dir: dir.path().into(),
        host_id,
        orphan_secs: 15,
        supervisor_pid: None,
    };
    let (mut host, _) = start_host(&spec);
    let mut conn = connect(&socket);
    send(&mut conn, &serde_json::json!({"op":"attach"}));
    let mut reader = BufReader::new(conn.try_clone().unwrap());
    let (waiting, _) = read_frames(&mut reader, |s| s.contains("waits up to 15 minutes"));
    assert!(waiting.contains("kind=auth:"), "{waiting}");
    assert!(waiting.contains(":waits=1\x1b\\"), "{waiting}");
    send(
        &mut conn,
        &serde_json::to_value(Frame::Input {
            hex: encode_hex(b"\r"),
        })
        .unwrap(),
    );
    let (text, exit) = read_frames(&mut reader, |_| false);
    assert!(text.contains("signed in and working"), "{text}");
    assert!(text.contains("state=done"), "{text}");
    assert_eq!(exit, Some(Some(0)));
    assert!(host.wait().unwrap().success());
}

/// The agent's provider refuses the prompt for its rate limit with the wait it asks for
/// (`retryAfterMs`): the worker reports the limit with its reset (`kind=limit`, `reset=`) and
/// stays open; the dispatcher's "continue" after the reset sends the stopped prompt again.
#[cfg(unix)]
#[test]
fn acp_terminal_waits_at_the_usage_limit_for_continue() {
    use gitoodo_core::agent::worker::gemini_args;
    use gitoodo_core::orchestration::config::WorkerPermissions;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("gemini");
    std::fs::write(&program, r#"#!/bin/sh
set -eu
read -r init
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
read -r new
echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"same"}}'
read -r first
echo '{"jsonrpc":"2.0","id":3,"error":{"code":-32603,"message":"Rate limit reached","data":{"type":"provider.rate-limit","retryAfterMs":30000}}}'
read -r again
case "$again" in *'"id":4'*first*) ;; *) exit 3 ;; esac
echo '{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}'
"#).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let host_id = handover::new_host_id().unwrap();
    let socket = handover::host_socket(dir.path(), &host_id);
    let spec = HostSpec {
        program: program.display().to_string(),
        args: gemini_args(
            None,
            "first",
            WorkerPermissions::Unattended,
            None,
            true,
            None,
        ),
        cwd: dir.path().into(),
        env: vec![],
        clean_env: true,
        agent: None,
        transcript: None,
        socket: socket.clone(),
        runs_dir: dir.path().into(),
        host_id,
        orphan_secs: 15,
        supervisor_pid: None,
    };
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let (mut host, _) = start_host(&spec);
    let mut conn = connect(&socket);
    send(&mut conn, &serde_json::json!({"op":"attach"}));
    let mut reader = BufReader::new(conn.try_clone().unwrap());
    let (waiting, _) = read_frames(&mut reader, |s| s.contains("once the limit resets"));
    let reset: u64 = waiting
        .split("kind=limit:")
        .nth(1)
        .and_then(|rest| rest.split(":reset=").nth(1))
        .and_then(|rest| rest.split('\x1b').next())
        .and_then(|r| r.parse().ok())
        .unwrap_or_else(|| panic!("a limit with its reset: {waiting}"));
    assert!((before + 30..before + 40).contains(&reset), "{reset}");
    send(
        &mut conn,
        &serde_json::to_value(Frame::Input {
            hex: encode_hex(b"continue\r"),
        })
        .unwrap(),
    );
    let (text, exit) = read_frames(&mut reader, |_| false);
    assert!(text.contains("state=done"), "{text}");
    assert_eq!(exit, Some(Some(0)));
    assert!(host.wait().unwrap().success());
}

fn send_line(stdin: &mut std::process::ChildStdin, spec: &HostSpec) {
    let mut line = serde_json::to_vec(spec).unwrap();
    line.push(b'\n');
    stdin.write_all(&line).unwrap();
}

/// A worker starting a daemon (two forks, its own session, `TERM` ignored) that writes its ID
/// to `$1`, then running on for `$2` seconds.
#[cfg(target_os = "macos")]
fn daemon_agent(pid_file: &Path, seconds: u32) -> Vec<String> {
    let script = format!(
        r#"perl -MPOSIX -e 'fork && exit; POSIX::setsid(); fork && exit; $SIG{{TERM}} = "IGNORE";
open STDOUT, ">", "/dev/null"; open STDERR, ">", "/dev/null";
open my $f, ">", "$ARGV[0].tmp"; print $f $$; close $f; rename "$ARGV[0].tmp", $ARGV[0];
sleep 90' '{}'; sleep {seconds}"#,
        pid_file.display()
    );
    vec!["-c".into(), script]
}

#[cfg(target_os = "macos")]
fn wait_for<T>(what: &str, mut get: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = get() {
            return value;
        }
        assert!(start.elapsed() < Duration::from_secs(40), "no {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(target_os = "macos")]
fn runs(pid: i32) -> bool {
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok()
}

/// A linked worktree with a run's host spec in `dir`.
#[cfg(target_os = "macos")]
fn daemon_spec(dir: &Path, seconds: u32) -> HostSpec {
    std::fs::write(dir.join(".git"), "gitdir: elsewhere\n").unwrap();
    let host_id = handover::new_host_id().unwrap();
    HostSpec {
        program: "/bin/sh".into(),
        args: daemon_agent(&dir.join("pid"), seconds),
        cwd: dir.into(),
        env: vec![("GITOODO_RUN_ID".into(), "0123456789abcdef".into())],
        clean_env: false,
        agent: None,
        transcript: None,
        socket: handover::host_socket(dir, &host_id),
        runs_dir: dir.into(),
        host_id,
        orphan_secs: 60,
        supervisor_pid: None,
    }
}

#[cfg(target_os = "macos")]
fn daemon_pid(dir: &Path) -> i32 {
    wait_for("daemon", || {
        std::fs::read_to_string(dir.join("pid")).ok()?.parse().ok()
    })
}

/// #2779: the host ends what its worker detached and writes each into its log.
#[cfg(target_os = "macos")]
#[test]
fn a_workers_end_ends_its_daemon_and_logs_it() {
    // Short: the host's socket lives here.
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let dir_path = dir.path().canonicalize().unwrap();
    let spec = daemon_spec(&dir_path, 1);
    let (mut host, _) = start_host(&spec);
    let daemon = daemon_pid(&dir_path);
    let mut conn = connect(&spec.socket);
    send(&mut conn, &serde_json::json!({"op":"attach"}));
    let (_, exit) = read_frames(&mut BufReader::new(conn.try_clone().unwrap()), |_| false);
    assert_eq!(exit, Some(Some(0)));
    assert!(!runs(daemon), "the daemon outlived its worker");
    drop(conn);
    assert!(host.wait().unwrap().success());
    // `start_host` points the log at `logs/` (GITOODO_LOG_DIR).
    let log = std::fs::read_to_string(dir_path.join("logs/worker-host.jsonl")).unwrap();
    for signal in ["SIGTERM", "SIGKILL"] {
        assert!(
            log.lines().any(|l| l.contains("worker.process_ended")
                && l.contains(&daemon.to_string())
                && l.contains(signal)),
            "{signal}: {log}"
        );
    }
    assert!(!log.contains("POSIX::setsid"), "no arguments in the log");
}

/// #2779: the launchd job's program ends them when its host died without doing so.
#[cfg(target_os = "macos")]
#[test]
fn the_job_in_front_ends_the_daemon_of_a_host_that_died() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let dir_path = dir.path().canonicalize().unwrap();
    let spec = daemon_spec(&dir_path, 60);
    let io = dir_path.join("io");
    std::fs::create_dir(&io).unwrap();
    for name in ["in", "out"] {
        let status = Command::new("/usr/bin/mkfifo").arg(io.join(name)).status();
        assert!(status.unwrap().success());
    }
    let mut front = Command::new(env!("CARGO_BIN_EXE_gitoodo"))
        .args(["worker-host", "--io"])
        .arg(&io)
        .env("HOME", &dir_path)
        .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
        .env_remove("XPC_SERVICE_NAME")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = std::fs::OpenOptions::new()
        .write(true)
        .open(io.join("in"))
        .unwrap();
    let env: Vec<(String, String)> = vec![
        ("HOME".into(), dir_path.display().to_string()),
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("GITOODO_TEST_FAKE_KEYCHAIN".into(), "1".into()),
    ];
    let mut payload = serde_json::to_string(&spec).unwrap();
    payload.push('\n');
    payload.push_str(&serde_json::json!({ "env": env }).to_string());
    payload.push('\n');
    input.write_all(payload.as_bytes()).unwrap();
    drop(input);
    let mut ready = String::new();
    BufReader::new(std::fs::File::open(io.join("out")).unwrap())
        .read_line(&mut ready)
        .unwrap();
    let ready: HostInfoLine = serde_json::from_str(&ready).unwrap();
    let daemon = daemon_pid(&dir_path);
    let host = nix::unistd::Pid::from_raw(i32::try_from(ready.pid.unwrap()).unwrap());
    nix::sys::signal::kill(host, nix::sys::signal::Signal::SIGKILL).unwrap();
    wait_for("end of the job", || front.try_wait().unwrap());
    assert!(!runs(daemon), "the daemon outlived its host");
}
