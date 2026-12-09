//! Real end-to-end run of the orchestrator against a forge (#570): the real `gitoodo classifier`
//! and `gitoodo dispatcher` processes, a scripted fake worker (no AI), the real forge API.
//!
//! Flow per merge style the repo allows: new issue, classification (`ready`), dispatch, worker,
//! question, answer, resume, pull request, merge. Everything the run creates is
//! removed again by a drop guard, also after a failure.
//!
//! Credentials come only from the environment (see `docs/e2e-forge.md`); without them the test
//! passes with a "skipped" message. The token is handed to `curl` through stdin and to the
//! daemons and `git` through their environment, never through a file, an argument or a log.

#![allow(
    clippy::print_stderr,
    clippy::panic,
    clippy::too_many_lines,
    reason = "one linear end-to-end scenario with panics as test failures"
)]
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "test helper, a panic is the failure")]
#![expect(clippy::expect_used, reason = "test helper, a panic is the failure")]

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_gitoodo");
const ACCOUNT: &str = "e2e";
/// Marks the issues this run held with `extern`, so a later run can release them if this one was
/// killed before its guard ran (job time limit, cancelled CI job).
const HOLD_MARK: &str = "e2e-held";
/// Body line of every issue the run creates; a later run deletes leftovers by it.
const ISSUE_MARK: &str = "Scripted end-to-end issue";
/// Title prefix of every pull request the fake worker opens.
const PR_MARK: &str = "e2e: change for #";
/// Title prefix of every person-opened pull request in the care-order rounds (#2379).
const PERSON_PR_MARK: &str = "e2e: person pr ";
/// Branch prefix of every person-opened pull request in the care-order rounds (#2379).
const PERSON_BRANCH_PREFIX: &str = "e2e-person-";
/// Git author identity used for the person's initial commit on a person-opened PR.
const PERSON_AUTHOR_NAME: &str = "Person Author";
const PERSON_AUTHOR_EMAIL: &str = "person@example.invalid";

/// Overall time limit of the run (`GITOODO_E2E_TIME_LIMIT_SECS`, default 30 minutes). Every wait
/// ends at it with a failed assertion, so the guard still cleans up; if a blocking call hangs
/// past it, [`Watchdog`] aborts the process with a clear message and the process log tails.
/// The clock starts once the run has its turn on the test repo ([`wait_for_earlier_runs`]):
/// waiting in the queue never uses up the run's own time.
fn deadline() -> Instant {
    static DEADLINE: OnceLock<Instant> = OnceLock::new();
    *DEADLINE.get_or_init(|| Instant::now() + Duration::from_secs(time_limit_secs()))
}

fn time_limit_secs() -> u64 {
    secs_from_env("GITOODO_E2E_TIME_LIMIT_SECS", 1800).max(1)
}

/// How long a run waits at most for earlier runs that are still alive
/// (`GITOODO_E2E_QUEUE_LIMIT_SECS`, default 30 minutes); a dead run never holds it up for long.
fn queue_limit_secs() -> u64 {
    secs_from_env("GITOODO_E2E_QUEUE_LIMIT_SECS", 1800).max(1)
}

/// Per-request HTTP timeout for forge API calls (`GITOODO_E2E_HTTP_TIMEOUT_SECS`, default 60s).
fn http_timeout_secs() -> u64 {
    secs_from_env("GITOODO_E2E_HTTP_TIMEOUT_SECS", 60).max(1)
}

/// Per-command git timeout (`GITOODO_E2E_GIT_TIMEOUT_SECS`, default 120s).
fn git_timeout_secs() -> u64 {
    secs_from_env("GITOODO_E2E_GIT_TIMEOUT_SECS", 120).max(1)
}

/// Maximum time granted to the drop cleanup after a failure (`GITOODO_E2E_CLEANUP_LIMIT_SECS`,
/// default 120s) before [`Watchdog`] terminates a stuck cleanup.
fn cleanup_limit_secs() -> u64 {
    secs_from_env("GITOODO_E2E_CLEANUP_LIMIT_SECS", 120).max(1)
}

fn secs_from_env(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

/// Tracks the process groups of running daemons and in-flight subprocesses (`curl`, `git`) so
/// [`Watchdog`] can terminate all of them before exiting when the overall time limit expires.
#[derive(Default)]
struct ProcessRegistry {
    pgids: Mutex<BTreeSet<i32>>,
}

impl ProcessRegistry {
    fn register(&self, pgid: i32) {
        self.pgids.lock().unwrap().insert(pgid);
    }

    fn unregister(&self, pgid: i32) {
        self.pgids.lock().unwrap().remove(&pgid);
    }

    fn kill_all(&self) {
        let pgids: Vec<i32> = self.pgids.lock().unwrap().iter().copied().collect();
        for pgid in pgids {
            kill_pgid(pgid);
        }
    }
}

fn run_registry() -> &'static Arc<ProcessRegistry> {
    static REGISTRY: OnceLock<Arc<ProcessRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Arc::new(ProcessRegistry::default()))
}

struct RegisteredPgid<'a> {
    registry: Option<&'a ProcessRegistry>,
    pgid: i32,
}

impl Drop for RegisteredPgid<'_> {
    fn drop(&mut self) {
        if let Some(registry) = self.registry {
            registry.unregister(self.pgid);
        }
    }
}

fn kill_pgid(pgid: i32) {
    let pid = nix::unistd::Pid::from_raw(pgid);
    let _ = nix::sys::signal::killpg(pid, nix::sys::signal::Signal::SIGKILL);
    let _ = nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGKILL);
}

#[derive(Debug)]
struct TimedOut;

fn wait_reap(child: &mut Child, limit: Duration) -> Option<std::process::ExitStatus> {
    let end = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        let now = Instant::now();
        if now >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20).min(end.saturating_duration_since(now)));
    }
}

fn spawn_stdout_reader(mut pipe: ChildStdout) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        buf
    })
}

fn spawn_stderr_reader(mut pipe: ChildStderr) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        buf
    })
}

/// Runs `command` in its own process group with a hard wall-clock `timeout`. On timeout the whole
/// process group (including `git-remote-http` or `askpass` helpers) receives `SIGKILL` and is reaped.
fn run_bounded(
    mut command: Command,
    stdin_bytes: Option<&[u8]>,
    timeout: Duration,
    registry: Option<&ProcessRegistry>,
) -> Result<Output, TimedOut> {
    command.process_group(0);
    let mut child = command.spawn().expect("spawning e2e subprocess");
    let pgid = i32::try_from(child.id()).unwrap();
    if let Some(registry) = registry {
        registry.register(pgid);
    }
    let _entry = RegisteredPgid { registry, pgid };

    if let Some(bytes) = stdin_bytes
        && let Some(mut stdin) = child.stdin.take()
    {
        let _ = stdin.write_all(bytes);
    }
    let out_reader = child.stdout.take().map(spawn_stdout_reader);
    let err_reader = child.stderr.take().map(spawn_stderr_reader);

    let Some(status) = wait_reap(&mut child, timeout) else {
        kill_pgid(pgid);
        let _ = child.kill();
        let _ = wait_reap(&mut child, Duration::from_secs(2));
        if let Some(reader) = out_reader {
            let _ = reader.join();
        }
        if let Some(reader) = err_reader {
            let _ = reader.join();
        }
        return Err(TimedOut);
    };

    let stdout = out_reader.map_or_else(Vec::new, |r| r.join().unwrap_or_default());
    let stderr = err_reader.map_or_else(Vec::new, |r| r.join().unwrap_or_default());
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn remove_run_dir(dir: &Path) {
    if std::env::var_os("GITOODO_E2E_KEEP_DIR").is_some() {
        return;
    }
    let end = Instant::now() + Duration::from_secs(2);
    while dir.exists() {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        if Instant::now() >= end {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

const LOG_TAIL_LINES: usize = 40;

fn tail_lines(path: &Path, max_lines: usize, keep: &dyn Fn(&str) -> bool) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| keep(l)).collect();
    let from = lines.len().saturating_sub(max_lines);
    lines[from..].join("\n")
}

fn is_meaningful_daemon_jsonl(line: &str) -> bool {
    !line.contains("\"level\":\"debug\"") && !line.contains("\"msg\":\"forge request\"")
}

/// Formats the last lines of the dispatcher, classifier and worker logs (plus satellite when
/// present), redacting `redact_token` if any line ever carried it.
fn format_process_logs(dir: &Path, redact_token: Option<&str>) -> String {
    let mut sections = Vec::new();
    for kind in ["classifier", "dispatcher", "worker", "satellite"] {
        let text = tail_lines(&dir.join(format!("{kind}.log")), LOG_TAIL_LINES, &|_| true);
        sections.push(format!("--- {kind} stderr (tail) ---\n{text}"));
    }
    for kind in ["classifier", "dispatcher"] {
        let text = tail_lines(
            &dir.join(format!("s/logs/{kind}.jsonl")),
            LOG_TAIL_LINES,
            &is_meaningful_daemon_jsonl,
        );
        sections.push(format!("--- {kind} log (tail) ---\n{text}"));
    }
    let sat_jsonl = dir.join("sat/s/logs/satellite.jsonl");
    if sat_jsonl.exists() {
        let text = tail_lines(&sat_jsonl, LOG_TAIL_LINES, &is_meaningful_daemon_jsonl);
        sections.push(format!("--- satellite log (tail) ---\n{text}"));
    }
    let joined = sections.join("\n");
    match redact_token.filter(|t| !t.is_empty()) {
        Some(token) => joined.replace(token, "***"),
        None => joined,
    }
}

fn format_watchdog_abort(
    dir: &Path,
    limit_env: &str,
    limit_secs: u64,
    phase: &str,
    activity: &str,
    redact_token: Option<&str>,
) -> String {
    let header = format!(
        "e2e_forge: overall time limit of {limit_secs}s ({limit_env}) exceeded during {phase} \
         (last activity: {activity}); aborting run"
    );
    let header = match redact_token.filter(|t| !t.is_empty()) {
        Some(token) => header.replace(token, "***"),
        None => header,
    };
    format!("{header}\n{}", format_process_logs(dir, redact_token))
}

struct WatchdogState {
    phase: &'static str,
    limit_env: &'static str,
    limit_secs: u64,
    deadline: Instant,
    activity: String,
    done: bool,
}

struct WatchdogShared {
    state: Mutex<WatchdogState>,
    cvar: Condvar,
}

static RUN_WATCHDOG: OnceLock<Arc<WatchdogShared>> = OnceLock::new();

fn note_activity(what: &str) {
    if let Some(shared) = RUN_WATCHDOG.get() {
        what.clone_into(&mut shared.state.lock().unwrap().activity);
    }
}

/// Background thread enforcing the run's overall deadline even when the test thread blocks inside
/// an external command, socket read, child wait or sleep.
struct Watchdog {
    shared: Arc<WatchdogShared>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    fn start_for_run(
        dir: PathBuf,
        token: String,
        registry: Arc<ProcessRegistry>,
        queue_secs: u64,
    ) -> Self {
        let watchdog = Self::start_with_abort(dir, token, registry, queue_secs, || {
            std::process::exit(101);
        });
        let _ = RUN_WATCHDOG.set(Arc::clone(&watchdog.shared));
        watchdog
    }

    fn start_with_abort(
        dir: PathBuf,
        token: String,
        registry: Arc<ProcessRegistry>,
        queue_secs: u64,
        abort: impl FnOnce() + Send + 'static,
    ) -> Self {
        let shared = Arc::new(WatchdogShared {
            state: Mutex::new(WatchdogState {
                phase: "queue wait",
                limit_env: "GITOODO_E2E_QUEUE_LIMIT_SECS",
                limit_secs: queue_secs,
                // Slight slack so `wait_for_earlier_runs` panics normally first when not hung.
                deadline: Instant::now()
                    + Duration::from_secs(queue_secs)
                    + Duration::from_secs(15),
                activity: "starting heartbeat".to_owned(),
                done: false,
            }),
            cvar: Condvar::new(),
        });
        let thread_shared = Arc::clone(&shared);
        let handle = std::thread::spawn(move || {
            let mut abort = Some(abort);
            loop {
                let guard = thread_shared.state.lock().unwrap();
                if guard.done {
                    return;
                }
                let now = Instant::now();
                if now >= guard.deadline {
                    let report = format_watchdog_abort(
                        &dir,
                        guard.limit_env,
                        guard.limit_secs,
                        guard.phase,
                        &guard.activity,
                        Some(&token),
                    );
                    drop(guard);
                    {
                        let mut stderr = std::io::stderr().lock();
                        let _ = writeln!(stderr, "{report}");
                        let _ = stderr.flush();
                    }
                    registry.kill_all();
                    remove_run_dir(&dir);
                    if let Some(abort_fn) = abort.take() {
                        abort_fn();
                    }
                    return;
                }
                let wait = guard.deadline.saturating_duration_since(now);
                let (_guard, _) = thread_shared.cvar.wait_timeout(guard, wait).unwrap();
            }
        });
        Self {
            shared,
            handle: Some(handle),
        }
    }

    fn begin_run(&self, run_deadline: Instant, limit_secs: u64) {
        let mut guard = self.shared.state.lock().unwrap();
        guard.phase = "test run";
        guard.limit_env = "GITOODO_E2E_TIME_LIMIT_SECS";
        guard.limit_secs = limit_secs;
        // 500 ms after `run_deadline` lets `wait_for` panic cleanly first when polling normally,
        // while aborting promptly when a single call hangs past `run_deadline`.
        guard.deadline = run_deadline + Duration::from_millis(500);
        drop(guard);
        self.shared.cvar.notify_all();
    }
}

fn notify_watchdog_cleanup() {
    if let Some(shared) = RUN_WATCHDOG.get() {
        let secs = cleanup_limit_secs();
        let mut guard = shared.state.lock().unwrap();
        guard.phase = "cleanup";
        guard.limit_env = "GITOODO_E2E_CLEANUP_LIMIT_SECS";
        guard.limit_secs = secs;
        guard.deadline = Instant::now() + Duration::from_secs(secs);
        "cleaning up test repository".clone_into(&mut guard.activity);
        drop(guard);
        shared.cvar.notify_all();
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().done = true;
        self.shared.cvar.notify_all();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// Prefix of every run's base branch `e2e-base-<ticket>`.
const BASE_PREFIX: &str = "e2e-base-";
/// Prefix of every run's heartbeat label `e2e-run-<ticket>`. The ticket is
/// `<start, unix seconds>-<run>`: the run's place in the queue, and the name its base branch shares.
const RUN_PREFIX: &str = "e2e-run-";
/// The heartbeat label's description is `alive <unix seconds>`, renewed every [`BEAT_EVERY`].
const BEAT_MARK: &str = "alive ";
const BEAT_EVERY: Duration = Duration::from_secs(30);
/// A run whose heartbeat is older than this is dead (killed, aborted, its machine gone): about
/// five beats missed, which also covers a few seconds of clock skew between two machines.
const STALE_AFTER_SECS: u64 = 150;

/// Queue order of a ticket: start first, then the run name.
fn ticket_key(ticket: &str) -> (u64, String) {
    let start = ticket
        .split_once('-')
        .and_then(|(secs, _)| secs.parse().ok())
        .unwrap_or(0);
    (start, ticket.to_owned())
}

/// Whether a heartbeat description written at `beat` is still fresh at `now`.
fn fresh(description: &str, now: u64) -> bool {
    description
        .strip_prefix(BEAT_MARK)
        .and_then(|s| s.trim().parse::<u64>().ok())
        .is_some_and(|beat| now.saturating_sub(beat) < STALE_AFTER_SECS)
}

/// Tickets of the runs whose heartbeat is fresh; `None` when the labels cannot be read.
fn live_tickets(api: &Api) -> Option<BTreeSet<String>> {
    let now = unix_now();
    Some(
        api.try_labels()?
            .iter()
            .filter(|l| fresh(l["description"].as_str().unwrap_or_default(), now))
            .filter_map(|l| {
                l["name"]
                    .as_str()?
                    .strip_prefix(RUN_PREFIX)
                    .map(str::to_owned)
            })
            .collect(),
    )
}

/// Waits until no earlier run that is still alive works on the shared repo. Two runs at once
/// destroy each other: each one's start sweep and cleanup delete the other's base branch, worker
/// branch and issues (a local run on 2026-11-19 lost its base branch and failed opening its pull
/// request with 404 that way). The earlier ticket goes first; a later run waits behind it with its
/// heartbeat already beating, so a third run waits behind both. A run that died stops beating and
/// is passed over after [`STALE_AFTER_SECS`] instead of a fixed window (lab run 15612 waited 22
/// minutes for the base branch of an aborted run and then ran out of its own time).
fn wait_for_earlier_runs(api: &Api, own: &str) {
    let own_key = ticket_key(own);
    let end = Instant::now() + Duration::from_secs(queue_limit_secs());
    let mut said: Option<Vec<String>> = None;
    loop {
        // A failed read says nothing about the others: wait and read again.
        let earlier = live_tickets(api).map(|live| {
            live.into_iter()
                .filter(|t| ticket_key(t) < own_key)
                .collect::<Vec<_>>()
        });
        if earlier.as_ref().is_some_and(Vec::is_empty) {
            if said.is_some() {
                eprintln!("e2e_forge: the earlier runs ended; this run starts");
            }
            return;
        }
        if let Some(earlier) = earlier
            && said.as_ref() != Some(&earlier)
        {
            eprintln!("e2e_forge: waiting for the run(s) {earlier:?} on the test repo to end");
            said = Some(earlier);
        }
        assert!(
            Instant::now() < end,
            "queue limit (GITOODO_E2E_QUEUE_LIMIT_SECS) reached: earlier runs {said:?} still alive"
        );
        let sleep_for = Duration::from_secs(10).min(end.saturating_duration_since(Instant::now()));
        std::thread::sleep(sleep_for);
    }
}

/// The run's place in the queue: its heartbeat label, renewed by a thread until the run and its
/// cleanup are over, then deleted. Created before anything else of the run and dropped last, so
/// a waiting run never sweeps while this one still cleans up.
struct Heartbeat {
    api: Api,
    id: u64,
    stop: Arc<AtomicBool>,
    beat: Option<std::thread::JoinHandle<()>>,
}

impl Heartbeat {
    fn start(api: &Api, ticket: &str) -> Self {
        let (status, made) = api.call(
            "POST",
            &api.repo_path("/labels"),
            Some(&json!({
                "name": format!("{RUN_PREFIX}{ticket}"),
                "color": "#64748b",
                "description": format!("{BEAT_MARK}{}", unix_now()),
            })),
        );
        assert_eq!(status, 201, "heartbeat label creation");
        let id = made["id"].as_u64().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let beat = {
            let (api, stop) = (api.clone(), Arc::clone(&stop));
            std::thread::spawn(move || {
                let mut next = Instant::now() + BEAT_EVERY;
                while !stop.load(Ordering::Relaxed) {
                    if Instant::now() >= next {
                        // A lost beat is no failure; the next one follows.
                        let _ = api.call(
                            "PATCH",
                            &api.repo_path(&format!("/labels/{id}")),
                            Some(&json!({ "description": format!("{BEAT_MARK}{}", unix_now()) })),
                        );
                        next = Instant::now() + BEAT_EVERY;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            })
        };
        Self {
            api: api.clone(),
            id,
            stop,
            beat: Some(beat),
        }
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(beat) = self.beat.take() {
            let _ = beat.join();
        }
        let cleanup_api = self.api.for_cleanup();
        let _ = cleanup_api.call(
            "DELETE",
            &cleanup_api.repo_path(&format!("/labels/{}", self.id)),
            None,
        );
    }
}

/// The run's base branch; deleted on drop, also when the run fails before its guard exists.
struct BaseBranch {
    api: Api,
    name: String,
}

impl Drop for BaseBranch {
    fn drop(&mut self) {
        self.api.for_cleanup().delete_branch(&self.name);
    }
}

/// Forge credentials from the environment; `None` skips the test.
struct Creds {
    url: String,
    token: String,
    repo: String,
}

fn creds() -> Option<Creds> {
    let url = std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?;
    let token = std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?;
    if url.is_empty() || token.is_empty() {
        return None;
    }
    let repo = std::env::var("GITOODO_E2E_REPO")
        .ok()
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "silvio/gitoodo-e2e".to_owned());
    Some(Creds {
        url: url.trim_end_matches('/').to_owned(),
        token,
        repo,
    })
}

/// Minimal forge client on `curl`; the token only travels through its stdin config, and every
/// request enforces its own HTTP and child-process timeout.
#[derive(Clone)]
struct Api {
    url: String,
    token: String,
    repo: String,
    timeout: Duration,
}

impl Api {
    fn new(url: String, token: String, repo: String) -> Self {
        Self {
            url,
            token,
            repo,
            timeout: Duration::from_secs(http_timeout_secs()),
        }
    }

    fn for_cleanup(&self) -> Self {
        Self {
            timeout: self.timeout.min(Duration::from_secs(15)),
            ..self.clone()
        }
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        note_activity(&format!("HTTP {method} {path}"));
        let secs = self.timeout.as_secs().max(1);
        let connect_secs = secs.min(15);
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let mut config = format!(
            "url = \"{}/api/v1{}\"\nrequest = \"{method}\"\nheader = \"Authorization: token {}\"\nheader = \"Content-Type: application/json\"\nconnect-timeout = {connect_secs}\nmax-time = {secs}\nsilent\nshow-error\nwrite-out = \"\\n%{{http_code}}\"\n",
            esc(&self.url),
            esc(path),
            esc(&self.token),
        );
        if let Some(body) = body {
            config.push_str(&format!("data = \"{}\"\n", esc(&body.to_string())));
        }
        let mut command = Command::new("curl");
        command
            .args(["-K", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let hard_limit = self.timeout + Duration::from_secs(5).min(self.timeout);
        let Ok(out) = run_bounded(
            command,
            Some(config.as_bytes()),
            hard_limit,
            Some(run_registry()),
        ) else {
            eprintln!("e2e_forge: HTTP {method} {path} timed out after {secs}s");
            return (0, Value::Null);
        };
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let (payload, status) = text.rsplit_once('\n').unwrap_or(("", "0"));
        let status = status.trim().parse().unwrap_or(0);
        (status, serde_json::from_str(payload).unwrap_or(Value::Null))
    }

    fn get(&self, path: &str) -> Value {
        let (status, value) = self.call("GET", path, None);
        assert!(
            status == 200,
            "GET {path} answered {status} (0 means timed out or unreachable)"
        );
        value
    }

    /// [`Self::get`] without the panic: `None` for any answer but 200 (a 404 of something another
    /// party deleted meanwhile, an unreachable forge). The cleanup uses only these.
    fn try_get(&self, path: &str) -> Option<Value> {
        let (status, value) = self.call("GET", path, None);
        (status == 200).then_some(value)
    }

    fn repo_path(&self, rest: &str) -> String {
        format!("/repos/{}{rest}", self.repo)
    }

    fn try_issue_numbers(&self) -> Option<BTreeSet<u64>> {
        let mut found = BTreeSet::new();
        for page in 1..20 {
            let list = self.try_get(
                &self.repo_path(&format!("/issues?state=all&type=all&limit=50&page={page}")),
            )?;
            let list = list.as_array()?;
            found.extend(list.iter().filter_map(|i| i["number"].as_u64()));
            if list.len() < 50 {
                break;
            }
        }
        Some(found)
    }

    fn issue_numbers(&self) -> BTreeSet<u64> {
        self.try_issue_numbers().expect("issue list")
    }

    fn try_labels(&self) -> Option<Vec<Value>> {
        self.try_get(&self.repo_path("/labels?limit=200"))?
            .as_array()
            .cloned()
    }

    fn label_names(&self) -> BTreeSet<String> {
        self.try_labels()
            .expect("label list")
            .iter()
            .filter_map(|l| l["name"].as_str().map(str::to_owned))
            .collect()
    }

    fn try_issue_labels(&self, number: u64) -> Option<BTreeSet<String>> {
        Some(
            self.try_get(&self.repo_path(&format!("/issues/{number}")))?["labels"]
                .as_array()?
                .iter()
                .filter_map(|l| l["name"].as_str().map(str::to_owned))
                .collect(),
        )
    }

    fn issue_labels(&self, number: u64) -> BTreeSet<String> {
        self.try_issue_labels(number)
            .unwrap_or_else(|| panic!("labels of issue {number}"))
    }

    fn label_id(&self, name: &str) -> Option<u64> {
        self.try_labels()
            .expect("label list")
            .iter()
            .find(|l| l["name"] == name)
            .and_then(|l| l["id"].as_u64())
    }

    /// Id of label `name`, created with `color` when the repo lacks it.
    fn ensure_label(&self, name: &str, color: &str) -> u64 {
        self.label_id(name).unwrap_or_else(|| {
            let (status, made) = self.call(
                "POST",
                &self.repo_path("/labels"),
                Some(&json!({ "name": name, "color": color })),
            );
            assert_eq!(status, 201, "{name} label creation");
            made["id"].as_u64().unwrap()
        })
    }

    fn delete_branch(&self, branch: &str) {
        let _ = self.call(
            "DELETE",
            &self.repo_path(&format!("/branches/{}", branch.replace('/', "%2F"))),
            None,
        );
    }

    fn try_branches(&self) -> Option<BTreeSet<String>> {
        Some(
            self.try_get(&self.repo_path("/branches?limit=200"))?
                .as_array()?
                .iter()
                .filter_map(|b| b["name"].as_str().map(str::to_owned))
                .collect(),
        )
    }

    fn branches(&self) -> BTreeSet<String> {
        self.try_branches().expect("branch list")
    }
}

/// Removes everything the run created; runs on drop, so also after a failed assertion.
struct Cleanup {
    api: Api,
    daemons: Vec<Child>,
    issues_before: BTreeSet<u64>,
    labels_of_before: Vec<(u64, BTreeSet<String>)>,
    labels_before: BTreeSet<String>,
    branches_before: BTreeSet<String>,
    dir: PathBuf,
}

impl Cleanup {
    fn stop_daemons(&mut self) {
        for child in &mut self.daemons {
            let pgid = i32::try_from(child.id()).unwrap();
            kill_pgid(pgid);
            let _ = child.kill();
            let _ = wait_reap(child, Duration::from_secs(10));
            run_registry().unregister(pgid);
        }
        self.daemons.clear();
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        notify_watchdog_cleanup();
        self.stop_daemons();
        if std::thread::panicking() {
            eprintln!("{}", format_process_logs(&self.dir, Some(&self.api.token)));
        }
        // A panic here, while the run already fails, aborts the process and skips the guards
        // after this one (lab run 15597: a 404 on an issue someone else had deleted meanwhile
        // left the base branch behind). So the cleanup reads only with the tolerant calls, and
        // anything that still panics is caught.
        let forge = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.clean_forge()));
        if forge.is_err() {
            eprintln!("e2e_forge: the cleanup of the test repo stopped early");
        }
        remove_run_dir(&self.dir);
    }
}

impl Cleanup {
    /// Everything the run created on the forge; never panics on a forge answer.
    fn clean_forge(&self) {
        let api = self.api.for_cleanup();
        // Issues and pull requests the run created (a pull request is an issue on Forgejo).
        for number in api.try_issue_numbers().unwrap_or_default() {
            if !self.issues_before.contains(&number) {
                let _ = api.call("DELETE", &api.repo_path(&format!("/issues/{number}")), None);
            }
        }
        // Worker branches that were not there before. Base branches stay: the run's own goes with
        // its `BaseBranch`, and any other belongs to a run waiting for this one to end.
        for branch in api.try_branches().unwrap_or_default() {
            if !self.branches_before.contains(&branch) && !branch.starts_with(BASE_PREFIX) {
                api.delete_branch(&branch);
            }
        }
        // Labels the daemons created (only those missing before the run). Heartbeats stay: the
        // run's own goes with its `Heartbeat`, any other belongs to a waiting run.
        for label in api.try_labels().unwrap_or_default() {
            let name = label["name"].as_str().unwrap_or_default();
            if !self.labels_before.contains(name) && !name.starts_with(RUN_PREFIX) {
                let id = label["id"].as_u64().unwrap_or_default();
                let _ = api.call("DELETE", &api.repo_path(&format!("/labels/{id}")), None);
            }
        }
        // The classifier also looks at issues that were there before; put their labels back.
        // An issue gone meanwhile (deleted by someone else) is skipped.
        let labels = api.try_labels().unwrap_or_default();
        for (number, names) in &self.labels_of_before {
            let Some(now) = api.try_issue_labels(*number) else {
                continue;
            };
            if now != *names {
                let ids: Vec<u64> = labels
                    .iter()
                    .filter(|l| names.contains(l["name"].as_str().unwrap_or_default()))
                    .filter_map(|l| l["id"].as_u64())
                    .collect();
                let _ = api.call(
                    "PUT",
                    &api.repo_path(&format!("/issues/{number}/labels")),
                    Some(&json!({ "labels": ids })),
                );
            }
        }
    }
}

fn is_e2e_leftover_item(item: &Value) -> bool {
    let title = item["title"].as_str().unwrap_or_default();
    let body = item["body"].as_str().unwrap_or_default();
    if item["pull_request"].is_null() {
        body.contains(ISSUE_MARK)
    } else {
        title.starts_with(PR_MARK) || title.starts_with(PERSON_PR_MARK)
    }
}

fn is_e2e_leftover_branch(
    branch: &str,
    own_base: &str,
    live: &BTreeSet<String>,
    swept_issues: &BTreeSet<u64>,
) -> bool {
    // Worker branches are `gitoodo/<issue>-<slug>`.
    let worker_of_swept = branch
        .strip_prefix("gitoodo/")
        .and_then(|rest| rest.split('-').next())
        .and_then(|n| n.parse::<u64>().ok())
        .is_some_and(|n| swept_issues.contains(&n));
    // A base branch whose run beats no more (or never did: the form before the heartbeat).
    let dead_base = branch
        .strip_prefix(BASE_PREFIX)
        .is_some_and(|ticket| branch != own_base && !live.contains(ticket));
    // Person-PR branches created by the care-order rounds (`e2e-person-*`).
    let person_branch = branch.starts_with(PERSON_BRANCH_PREFIX);
    dead_base || worker_of_swept || person_branch
}

/// Removes what an earlier run left behind when it was killed before its guard ran (job time
/// limit, cancelled CI job, an abort): its issues and pull requests (recognised by their marks),
/// its base, worker and person-PR branches and stale heartbeat, the satellite label, and the
/// `extern` hold on the issues it marked. Runs only after [`wait_for_earlier_runs`]: no earlier
/// run works any more, and a later one waits without issues or base branch of its own, so only the
/// live heartbeats (and this run's base branch, `own`) must stay.
fn sweep_earlier_runs(api: &Api, own: &str) {
    let live = live_tickets(api).expect("heartbeat labels");
    let mut swept = 0_usize;
    let mut numbers = BTreeSet::new();
    for page in 1..20 {
        let list =
            api.get(&api.repo_path(&format!("/issues?state=all&type=all&limit=50&page={page}")));
        let list = list.as_array().unwrap();
        for item in list {
            if is_e2e_leftover_item(item) {
                numbers.extend(item["number"].as_u64());
            }
        }
        if list.len() < 50 {
            break;
        }
    }
    for number in &numbers {
        let _ = api.call("DELETE", &api.repo_path(&format!("/issues/{number}")), None);
        swept += 1;
    }
    for branch in api.branches() {
        if is_e2e_leftover_branch(&branch, own, &live, &numbers) {
            api.delete_branch(&branch);
            swept += 1;
        }
    }
    for label in api.try_labels().expect("label list") {
        let name = label["name"].as_str().unwrap_or_default();
        if name
            .strip_prefix(RUN_PREFIX)
            .is_some_and(|ticket| !live.contains(ticket))
        {
            let id = label["id"].as_u64().unwrap_or_default();
            let _ = api.call("DELETE", &api.repo_path(&format!("/labels/{id}")), None);
            swept += 1;
        }
    }
    if let Some(mark) = api.label_id(HOLD_MARK) {
        let hold = api.label_id("extern");
        let held = api.get(&api.repo_path(&format!(
            "/issues?state=all&type=all&limit=50&labels={HOLD_MARK}"
        )));
        for item in held.as_array().unwrap() {
            let number = item["number"].as_u64().unwrap();
            if let Some(hold) = hold {
                let _ = api.call(
                    "DELETE",
                    &api.repo_path(&format!("/issues/{number}/labels/{hold}")),
                    None,
                );
            }
            swept += 1;
        }
        // Deleting the mark also takes it off every issue.
        let _ = api.call("DELETE", &api.repo_path(&format!("/labels/{mark}")), None);
    }
    if let Some(sat) = api.label_id(&format!("host:{SATELLITE}")) {
        let _ = api.call("DELETE", &api.repo_path(&format!("/labels/{sat}")), None);
        swept += 1;
    }
    if swept > 0 {
        eprintln!("e2e_forge: removed {swept} leftovers of an earlier, aborted run");
    }
}

/// Like [`wait_for`], but `None` after `secs` instead of a panic, so the caller can say what it saw.
fn wait_for_or_timeout<T>(secs: u64, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let end = (Instant::now() + Duration::from_secs(secs)).min(deadline());
    loop {
        if let Some(value) = probe() {
            return Some(value);
        }
        let now = Instant::now();
        if now >= end {
            return None;
        }
        std::thread::sleep(Duration::from_secs(2).min(end.saturating_duration_since(now)));
    }
}

/// The checkout this test runs from (its HEAD and any `e2e-*` file in it), or `None` outside a
/// git checkout. A scripted worker that ran in the wrong folder once committed into it, and the
/// commit was shipped with the next push (2026-11-30); the test now fails when this changes.
fn host_checkout_state() -> Option<String> {
    let run = |args: &[&str]| {
        let mut command = Command::new("git");
        command
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        run_bounded(command, None, Duration::from_secs(15), Some(run_registry()))
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let head = run(&["rev-parse", "HEAD"])?;
    let stray: Vec<String> = run(&["status", "--porcelain", "--untracked-files=all"])?
        .lines()
        .filter(|line| {
            line.rsplit('/')
                .next()
                .is_some_and(|name| name.starts_with("e2e-"))
                || line.get(3..).is_some_and(|path| path.starts_with("e2e-"))
        })
        .map(str::to_owned)
        .collect();
    Some(format!("HEAD {}\n{}", head.trim(), stray.join("\n")))
}

fn wait_for<T>(what: &str, secs: u64, mut probe: impl FnMut() -> Option<T>) -> T {
    let end = (Instant::now() + Duration::from_secs(secs)).min(deadline());
    loop {
        note_activity(&format!("waiting for: {what}"));
        if let Some(value) = probe() {
            return value;
        }
        let now = Instant::now();
        assert!(
            now < deadline(),
            "run time limit (GITOODO_E2E_TIME_LIMIT_SECS) reached waiting for: {what}"
        );
        assert!(now < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_secs(2).min(end.saturating_duration_since(now)));
    }
}

fn sleep_within_deadline(what: &str, duration: Duration) {
    note_activity(what);
    let target = Instant::now() + duration;
    let end = target.min(deadline());
    let wait = end.saturating_duration_since(Instant::now());
    if !wait.is_zero() {
        std::thread::sleep(wait);
    }
    assert!(
        Instant::now() < deadline() || target <= deadline(),
        "run time limit (GITOODO_E2E_TIME_LIMIT_SECS) reached during: {what}"
    );
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn git_with_timeout(
    dir: &Path,
    askpass: &Path,
    token: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<(), String> {
    let sub = args.first().copied().unwrap_or("");
    note_activity(&format!("git {sub}"));
    let secs = timeout.as_secs().max(1);
    let connect_secs = secs.min(15);
    let low_speed_secs = secs.min(30);
    // No system or user git config: a credential helper there (e.g. Homebrew git's osxkeychain)
    // would store the token or block on a keychain prompt. Explicit HTTP connect/stall limits
    // plus a hard process-group timeout keep a stalled remote from blocking the test.
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .args([
            "-c",
            "credential.helper=",
            "-c",
            &format!("http.connectTimeout={connect_secs}"),
            "-c",
            "http.lowSpeedLimit=1000",
            "-c",
            &format!("http.lowSpeedTime={low_speed_secs}"),
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ASKPASS", askpass)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("E2E_TOKEN", token)
        .env("E2E_USER", "e2e")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match run_bounded(command, None, timeout, Some(run_registry())) {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(format!("git {sub} failed ({})", out.status)),
        Err(TimedOut) => Err(format!("git {sub} timed out after {secs}s")),
    }
}

fn git(dir: &Path, askpass: &Path, token: &str, args: &[&str]) {
    let timeout = Duration::from_secs(git_timeout_secs());
    git_with_timeout(dir, askpass, token, args, timeout).unwrap_or_else(|err| panic!("{err}"));
}

struct Setup {
    dir: PathBuf,
    config: PathBuf,
    state: PathBuf,
    worker: PathBuf,
    login: String,
    base: String,
    use_default_branch: bool,
    /// Where the dispatcher expects the repo clone; the satellite round points it at a clone
    /// whose `origin` is a local mirror, so the satellite never needs forge credentials.
    clone_root: PathBuf,
}

/// Name of the satellite host in the satellite round (`host:<name>` label pins the issue).
const SATELLITE: &str = "sat";

fn config_for(setup: &Setup, c: &Creds, method: gitoodo_core::model::MergeMethod, sat: bool) {
    use gitoodo_core::orchestration::config::{Backlog, Config, HostConfig, RepoConfig, RepoState};
    let mut config = Config::default();
    config.dispatch.worktree_root = setup.dir.join("w").display().to_string();
    config.dispatch.clone_root = setup.clone_root.display().to_string();
    if sat {
        config.hosts = vec![HostConfig {
            name: SATELLITE.to_owned(),
            ssh: "fake".to_owned(),
            ..HostConfig::default()
        }];
    }
    config.dispatch.agent_programs.set(
        gitoodo_core::agent::AgentKind::ClaudeCode,
        &setup.worker.display().to_string(),
    );
    config.dispatch.merge_method = method;
    config.dispatch.max_workers = 2;
    // A busy developer machine must not hold the test back on the memory floor or core ratio.
    config.dispatch.min_free_memory_mb = 0;
    config.dispatch.cores_per_worker = 1;
    config.repos = vec![RepoConfig {
        account_id: ACCOUNT.to_owned(),
        full_name: c.repo.clone(),
        human: Some(setup.login.clone()),
        releases: false,
        state: RepoState::Active,
        merge_method: Some(method),
        implicit_state: false,
        weight: Default::default(),
        rules_off: BTreeSet::new(),
        local_path: None,
        score: None,
        required_checks: Vec::new(),
        backlog: Backlog::Ask,
        adopted_at: None,
        label_spec_link: false,
        routes: Vec::new(),
        worker_permissions: gitoodo_core::orchestration::config::WorkerPermissions::Unattended,
        worker_follow_ups: true,
        triage: true,
        triage_backlog: true,
        triage_rules: String::new(),
        context_optimization: true,
        follow_up_approval: None,
        worker_sub_agents: false,
        worker_mcp_servers: Vec::new(),
        worktree_files: Vec::new(),
        checkout_files: Vec::new(),
        forge_language: None,
        version: None,
        release_rules: None,
        release_automations: None,
        release_session_task: None,
        release_focus: Default::default(),
        release_focus_overflow: false,
        release_focus_admitted: Vec::new(),
        test_account: None,
        integration_branch: (!setup.use_default_branch).then(|| setup.base.clone()),
        release_branch: None,
        pr_review: Default::default(),
    }];
    config.save(&setup.config).unwrap();
}

/// `PATH` for the daemons and the satellite: the stub agent first (see [`stub_agent`]).
fn daemon_path(setup: &Setup) -> String {
    format!(
        "{}:{}",
        setup.dir.join("bin").display(),
        std::env::var("PATH").unwrap_or_default()
    )
}

/// A stub `claude` CLI. The worker is the scripted fake (Claude Code's program), but a satellite reports
/// the agent as not ready when its CLI is missing, and the dispatcher then never restarts the
/// parked worker there after the answer ("waiting for worker capacity"). On a developer machine
/// the real CLI hid that; a CI guest has none (lab run 959). The stub makes every machine alike;
/// it answers `--version` and refuses everything else, so an unexpected agent start fails loudly.
fn stub_agent(dir: &Path) {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    script(
        &bin.join("claude"),
        "#!/bin/sh\n\
         if [ \"$1\" = --version ]; then echo '0.0.0 (gitoodo e2e stub)'; exit 0; fi\n\
         echo 'gitoodo e2e: stub claude, the scripted worker replaces the agent' >&2\n\
         exit 1\n",
    );
    // The other agents' CLIs refuse everything: the dispatcher's usage poll would otherwise run
    // the machine's real ones in the run's setup, where they are signed out, and a signed-out
    // `agy -p` opens a sign-in page in the developer's browser on every run.
    for program in ["agy", "codex", "gemini", "opencode", "pi"] {
        script(
            &bin.join(program),
            "#!/bin/sh\n\
             echo 'gitoodo e2e: stub agent, never the real CLI' >&2\n\
             exit 1\n",
        );
    }
}

fn start(setup: &Setup, c: &Creds, kind: &str, sat: bool) -> Child {
    let exe_dir = Path::new(EXE).parent().unwrap();
    let path = format!("{}:{}", exe_dir.display(), daemon_path(setup));
    let log = std::fs::File::create(setup.dir.join(format!("{kind}.log"))).unwrap();
    let mut command = Command::new(EXE);
    if sat && kind == "dispatcher" {
        // The bridge to the satellite is a local fake `ssh` that runs `gitoodo satellite --stdio`.
        command.env("GITOODO_SSH", setup.dir.join("fake-ssh"));
    }
    let child = command
        .arg(kind)
        // Inside the run folder: a process started without its own folder never lands in the
        // checkout the test runs from.
        .current_dir(&setup.dir)
        .env("GITOODO_CONFIG_DIR", &setup.config)
        .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
        .env("GITOODO_STATE_DIR", &setup.state)
        .env(gitoodo_core::secrets::service_token_env(ACCOUNT), &c.token)
        .env("PATH", path)
        .env("E2E_MARKERS", setup.dir.join("m"))
        .env("E2E_GITOODO", EXE)
        .env("E2E_LOGIN", &setup.login)
        .env_remove("XDG_RUNTIME_DIR")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    run_registry().register(i32::try_from(child.id()).unwrap());
    child
}

/// The satellite: its own state and config folders (a separate host identity), no forge token, no
/// git credentials. `fake-ssh` is what the main host's dispatcher "connects" through.
fn start_satellite(setup: &Setup) -> Child {
    let sat = setup.dir.join("sat");
    // Its own home: the satellite keeps clones and worktrees under `~/gitoodo`, which must not
    // land in the home of the person running the test.
    let (state, config, home) = (sat.join("s"), sat.join("c"), sat.join("home"));
    for d in [&state, &config, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    script(
        &setup.dir.join("fake-ssh"),
        &format!(
            "#!/bin/sh\nexport HOME='{}' GITOODO_STATE_DIR='{}' GITOODO_CONFIG_DIR='{}'\nexec '{EXE}' satellite --stdio\n",
            home.display(),
            state.display(),
            config.display()
        ),
    );
    let log = std::fs::File::create(setup.dir.join("satellite.log")).unwrap();
    // A clean environment: only what the worker script needs, never the forge token.
    let child = Command::new(EXE)
        .arg("satellite")
        .current_dir(&sat)
        .env_clear()
        .env("PATH", daemon_path(setup))
        .env("HOME", &home)
        .env("GITOODO_CONFIG_DIR", &config)
        .env("GITOODO_STATE_DIR", &state)
        .env(gitoodo_core::keep_awake::TEST_OFF_ENV, "1")
        .env("E2E_MARKERS", setup.dir.join("m"))
        .env("E2E_GITOODO", EXE)
        .env("E2E_LOGIN", &setup.login)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    run_registry().register(i32::try_from(child.id()).unwrap());
    wait_for("satellite service socket", 20, || {
        state.join("satellite.sock").exists().then_some(())
    });
    child
}

/// Number of parents of the head commit of `branch`.
fn head_parents(api: &Api, branch: &str) -> usize {
    api.get(&api.repo_path(&format!("/branches/{}", branch.replace('/', "%2F"))))["commit"]["id"]
        .as_str()
        .map(|sha| {
            let commit = api.get(&api.repo_path(&format!("/git/commits/{sha}")));
            commit["parents"].as_array().map_or(0, Vec::len)
        })
        .unwrap()
}

/// One issue through the whole flow with merge style `method`.
fn run_flow(
    api: &Api,
    guard: &mut Cleanup,
    setup: &Setup,
    c: &Creds,
    method: gitoodo_core::model::MergeMethod,
    name: &str,
    sat: bool,
) {
    config_for(setup, c, method, sat);
    // The guard owns the daemons, so a failed assertion still stops them.
    if sat {
        guard.daemons.push(start_satellite(setup));
    }
    guard.daemons.push(start(setup, c, "classifier", sat));
    guard.daemons.push(start(setup, c, "dispatcher", sat));

    // In the satellite round a `host:sat` label pins the issue to the satellite.
    let labels: Vec<u64> = if sat {
        let (status, made) = api.call(
            "POST",
            &api.repo_path("/labels"),
            Some(&json!({ "name": format!("host:{SATELLITE}"), "color": "#0ea5e9" })),
        );
        assert_eq!(status, 201, "host label creation");
        vec![made["id"].as_u64().unwrap()]
    } else {
        Vec::new()
    };

    // 1. New issue from a trusted author with a complete body.
    let (status, issue) = api.call(
        "POST",
        &api.repo_path("/issues"),
        Some(&json!({
            "title": format!("e2e {name}{} run", if sat { " satellite" } else { "" }),
            "labels": labels,
            // The `Einordnung:` line gives the classifier a complete classification, so it
            // lifts `einordnung:fehlt` and the issue becomes dispatchable.
            "body": format!("{ISSUE_MARK} for merge style {name}; the fake worker adds one file.\n\nEinordnung: typ:feature release:später"),
        })),
    );
    assert_eq!(status, 201, "issue creation");
    let number = issue["number"].as_u64().unwrap();
    let id = format!("e2e-{number}");

    // 2. Worker asks its question: the block comment exists and the issue waits for a human.
    // A question `gitoodo ask` refuses never reaches the forge; say so at once instead of
    // waiting out the timeout (lab runs 1084 to 1330 timed out on a refused context, #949).
    let refused = setup.dir.join(format!("m/ask-failed-{number}"));
    wait_for("worker question block", 240, || {
        assert!(
            !refused.exists(),
            "gitoodo ask refused the worker's question (reason in the worker stderr below)"
        );
        let comments = api.get(&api.repo_path(&format!("/issues/{number}/comments")));
        comments
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["body"].as_str().is_some_and(|b| b.contains(&id)))
            .then_some(())
    });
    // The label follows the comment in a second request: reading the labels right after the
    // comment raced it (lab run 962 saw `gitoodo, in-progress` 1 s after the question).
    let mut labels = BTreeSet::new();
    let flagged = wait_for_or_timeout(60, || {
        labels = api.issue_labels(number);
        labels.contains("needs-human").then_some(())
    });
    assert!(
        flagged.is_some(),
        "question must flag needs-human, labels {labels:?}"
    );
    let worker_dir = setup.use_default_branch.then(|| {
        let path = std::fs::read_to_string(setup.dir.join(format!("m/ran-{number}"))).unwrap();
        let path = PathBuf::from(path.trim());
        assert!(
            path.is_absolute() && path.is_dir(),
            "worker worktree exists"
        );
        path
    });

    // 3. Answer; the worker resumes, opens its pull request, the dispatcher merges it.
    let (status, _) = api.call(
        "POST",
        &api.repo_path(&format!("/issues/{number}/comments")),
        Some(&json!({ "body": format!("<!-- gitoodo:answer v2 id=\"{id}\" -->\n1 yes") })),
    );
    assert_eq!(status, 201, "answer comment");

    // 4. The test repo has no CI, so report the green status the scheduled merge waits for.
    let mut round = 0_u32;
    let pr_number = wait_for("pull request merged", 300, || {
        let pulls = api.get(&api.repo_path("/pulls?state=all&limit=50"));
        // Matched by title: the head ref is gone once the forge deleted the merged branch.
        let title = format!("{PR_MARK}{number}");
        let pull = pulls
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["title"].as_str() == Some(title.as_str()))?;
        if pull["merged"] == true {
            return pull["number"].as_u64();
        }
        // Reported again every round: the forge acts on a status only once the dispatcher has
        // scheduled the auto-merge, which can come after the first report.
        round += 1;
        let sha = pull["head"]["sha"].as_str()?;
        api.call(
            "POST",
            &api.repo_path(&format!("/statuses/{sha}")),
            Some(&json!({ "state": "success", "context": "e2e/gate", "description": format!("round {round}") })),
        );
        None
    });

    // 5. The pull request merged into the run's base branch, in the requested style.
    let pull = api.get(&api.repo_path(&format!("/pulls/{pr_number}")));
    assert_eq!(pull["merged"], true, "pull request merged ({name})");
    assert_eq!(pull["base"]["ref"], setup.base.as_str());
    let parents = head_parents(api, &setup.base);
    let want = usize::from(method == gitoodo_core::model::MergeMethod::Merge) + 1;
    assert_eq!(
        parents, want,
        "head of base after {name} merge has {parents} parents"
    );
    let file = api.call(
        "GET",
        &api.repo_path(&format!("/contents/e2e-{number}.txt?ref={}", setup.base)),
        None,
    );
    assert_eq!(file.0, 200, "worker file reached the base branch ({name})");

    // The dispatcher closes the issue itself after the merge (the forge would do it only for
    // merges into the default branch), so the issue must end closed in every round.
    wait_for("issue closed after the merge", 90, || {
        let issue = api.get(&api.repo_path(&format!("/issues/{number}")));
        (issue["state"] == "closed").then_some(())
    });

    if let Some(worker_dir) = worker_dir {
        // Check before the harness guard removes the run directory.
        wait_for("dispatcher removed the merged worktree", 90, || {
            (!worker_dir.exists()).then_some(())
        });
        eprintln!(
            "single-main: worker started, PR #{pr_number} merged into main, worktree removed"
        );
    }

    if sat {
        // The pull request came from the main host's account path: its author is the connected
        // account, it links the issue, and the satellite holds no account or token at all.
        assert_eq!(pull["user"]["login"], setup.login.as_str());
        assert!(
            pull["body"]
                .as_str()
                .is_some_and(|b| b.contains(&format!("Closes #{number}"))),
            "pull request body links the issue"
        );
        let config_files = std::fs::read_dir(setup.dir.join("sat/c")).unwrap().count();
        assert_eq!(config_files, 0, "the satellite has no settings or accounts");
        let log = std::fs::read_to_string(setup.dir.join("worker.log")).unwrap_or_default();
        assert!(
            log.contains("GITOODO_SATELLITE") || log.contains("sat/s"),
            "the satellite worker delivered through the satellite"
        );
    }

    // 6. Stop the daemons of this round; the next style starts clean.
    guard.stop_daemons();
}

fn verify_care_commit_identity(
    commit: &Value,
    expected: &gitoodo_core::care_order::book::Identity,
) -> Result<(), String> {
    let author_name = commit["commit"]["author"]["name"]
        .as_str()
        .unwrap_or_default();
    let author_email = commit["commit"]["author"]["email"]
        .as_str()
        .unwrap_or_default();
    let committer_name = commit["commit"]["committer"]["name"]
        .as_str()
        .unwrap_or_default();
    let committer_email = commit["commit"]["committer"]["email"]
        .as_str()
        .unwrap_or_default();
    if author_name == PERSON_AUTHOR_NAME || author_email == PERSON_AUTHOR_EMAIL {
        return Err(format!(
            "care worker commit used person identity {author_name} <{author_email}>"
        ));
    }
    if committer_name == PERSON_AUTHOR_NAME || committer_email == PERSON_AUTHOR_EMAIL {
        return Err(format!(
            "care worker commit committer used person identity {committer_name} <{committer_email}>"
        ));
    }
    if author_name != expected.name || author_email != expected.email {
        return Err(format!(
            "care worker commit author was {author_name} <{author_email}>, expected {} <{}>",
            expected.name, expected.email
        ));
    }
    if committer_name != expected.name || committer_email != expected.email {
        return Err(format!(
            "care worker commit committer was {committer_name} <{committer_email}>, expected {} <{}>",
            expected.name, expected.email
        ));
    }
    Ok(())
}

fn log_shows_care_event(log: &str, event: &str, pull: u64, require_stopped_worker: bool) -> bool {
    log.lines().any(|line| {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        // Log schema v2 keeps an event's own fields under `ctx`.
        let ctx = &entry["ctx"];
        if entry["event"].as_str() != Some(event) || ctx["pull"].as_u64() != Some(pull) {
            return false;
        }
        if require_stopped_worker && ctx["stopped_worker"].as_bool() != Some(true) {
            return false;
        }
        true
    })
}

fn post_status(api: &Api, sha: &str, state: &str, description: &str) {
    let (status, _) = api.call(
        "POST",
        &api.repo_path(&format!("/statuses/{sha}")),
        Some(&json!({
            "state": state,
            "context": "e2e/gate",
            "description": description,
        })),
    );
    assert_eq!(status, 201, "posting {state} commit status on {sha}");
}

fn process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Pushes a person-authored branch off `setup.base` and opens a pull request on the forge.
#[expect(
    clippy::too_many_arguments,
    reason = "test helper for person PR creation"
)]
fn create_person_pr(
    api: &Api,
    setup: &Setup,
    c: &Creds,
    askpass: &Path,
    branch: &str,
    file: &str,
    title: &str,
    body: &str,
) -> (u64, String) {
    let person_dir = setup.dir.join("person");
    let clone_url = format!("{}/{}.git", c.url, c.repo);
    if !person_dir.exists() {
        git(
            &setup.dir,
            askpass,
            &c.token,
            &["clone", "-q", "-b", &setup.base, &clone_url, "person"],
        );
    } else {
        git(&person_dir, askpass, &c.token, &["fetch", "-q", "origin"]);
    }
    git(
        &person_dir,
        askpass,
        &c.token,
        &[
            "checkout",
            "-q",
            "-B",
            branch,
            &format!("origin/{}", setup.base),
        ],
    );
    std::fs::write(
        person_dir.join(file),
        format!("person change on {branch}\n"),
    )
    .unwrap();
    git(&person_dir, askpass, &c.token, &["add", file]);
    git(
        &person_dir,
        askpass,
        &c.token,
        &[
            "-c",
            &format!("user.name={PERSON_AUTHOR_NAME}"),
            "-c",
            &format!("user.email={PERSON_AUTHOR_EMAIL}"),
            "commit",
            "-q",
            "-m",
            &format!("person: initial change on {branch}"),
        ],
    );
    git(
        &person_dir,
        askpass,
        &c.token,
        &["push", "-q", "origin", &format!("HEAD:refs/heads/{branch}")],
    );
    let (status, pr) = api.call(
        "POST",
        &api.repo_path("/pulls"),
        Some(&json!({
            "title": title,
            "body": body,
            "head": branch,
            "base": setup.base,
        })),
    );
    assert_eq!(status, 201, "person pull request creation");
    let number = pr["number"].as_u64().unwrap();
    let sha = pr["head"]["sha"].as_str().unwrap().to_owned();
    (number, sha)
}

/// Person-opened pull request handed over with `gitoodo:care` (#2374, #2379):
/// red check triggers repair on the same branch under Gitoodo's write-account commit identity;
/// once checks turn green, the PR stays open without an automatic merge.
fn run_person_care_flow(
    api: &Api,
    guard: &mut Cleanup,
    setup: &Setup,
    c: &Creds,
    askpass: &Path,
    method: gitoodo_core::model::MergeMethod,
    branch: &str,
) {
    std::fs::remove_dir_all(&setup.state).ok();
    std::fs::create_dir_all(&setup.state).unwrap();
    config_for(setup, c, method, false);

    let (pr_number, initial_sha) = create_person_pr(
        api,
        setup,
        c,
        askpass,
        branch,
        "e2e-person-care.txt",
        &format!("{PERSON_PR_MARK}care ({branch})"),
        "Scripted end-to-end person pull request for care handover and repair.",
    );

    // 1. Report a failing check on the initial head, then hand over with `gitoodo:care` (person merges).
    post_status(api, &initial_sha, "failure", "initial failing check");
    let care_label = api.ensure_label(gitoodo_core::orchestration::catalog::CARE, "#0ea5e9");
    let (status, _) = api.call(
        "POST",
        &api.repo_path(&format!("/issues/{pr_number}/labels")),
        Some(&json!({ "labels": [care_label] })),
    );
    assert_eq!(status, 200, "adding gitoodo:care label to person PR");

    guard.daemons.push(start(setup, c, "dispatcher", false));

    // 2. Dispatcher accepts the care order, detects the failing check, and the worker pushes a
    // repair commit onto the same branch.
    let new_sha = wait_for("care worker repair commit on person PR", 240, || {
        let pr = api.get(&api.repo_path(&format!("/pulls/{pr_number}")));
        let sha = pr["head"]["sha"].as_str()?;
        (sha != initial_sha).then(|| sha.to_owned())
    });

    let pr = api.get(&api.repo_path(&format!("/pulls/{pr_number}")));
    assert_eq!(
        pr["head"]["ref"].as_str(),
        Some(branch),
        "repair landed on the person's branch"
    );
    let fix_file = api.call(
        "GET",
        &api.repo_path(&format!(
            "/contents/e2e-care-fix-{pr_number}.txt?ref={branch}"
        )),
        None,
    );
    assert_eq!(fix_file.0, 200, "repair file exists on the person's branch");

    // 3. Commit identity: worker commit uses Gitoodo's write account, never the person's identity.
    let commit = api.get(&api.repo_path(&format!("/git/commits/{new_sha}")));
    let expected = gitoodo_core::care_order::book::identity(
        gitoodo_core::model::ForgeKind::Gitea,
        &c.url,
        &setup.login,
    );
    verify_care_commit_identity(&commit, &expected).unwrap_or_else(|err| panic!("{err}"));

    // 4. Report green checks on the repaired head and confirm the PR stays open (no auto-merge).
    post_status(api, &new_sha, "success", "repaired check");
    wait_for("green combined status on repaired person PR", 30, || {
        let combined = api.get(&api.repo_path(&format!("/commits/{new_sha}/status")));
        (combined["state"].as_str() == Some("success")).then_some(())
    });
    // Allow multiple dispatcher merge ticks to pass and prove no automatic merge occurs.
    sleep_within_deadline(
        "waiting across dispatcher ticks on person care PR",
        Duration::from_secs(20),
    );

    let pr_after = api.get(&api.repo_path(&format!("/pulls/{pr_number}")));
    assert_eq!(
        pr_after["state"].as_str(),
        Some("open"),
        "person PR with gitoodo:care must remain open after green checks"
    );
    assert_eq!(
        pr_after["merged"], false,
        "person PR with gitoodo:care must not auto-merge"
    );
    let on_base = api.call(
        "GET",
        &api.repo_path(&format!(
            "/contents/e2e-care-fix-{pr_number}.txt?ref={}",
            setup.base
        )),
        None,
    );
    assert_eq!(
        on_base.0, 404,
        "repair file must not have been merged into the base branch"
    );

    guard.stop_daemons();
}

/// Person-opened pull request withdrawn while a care worker is actively running (#2374, #2379):
/// removing the care label stops the running worker and prevents any further commit or merge.
fn run_person_withdrawal_flow(
    api: &Api,
    guard: &mut Cleanup,
    setup: &Setup,
    c: &Creds,
    askpass: &Path,
    method: gitoodo_core::model::MergeMethod,
    branch: &str,
) {
    std::fs::remove_dir_all(&setup.state).ok();
    std::fs::create_dir_all(&setup.state).unwrap();
    config_for(setup, c, method, false);

    let (pr_number, initial_sha) = create_person_pr(
        api,
        setup,
        c,
        askpass,
        branch,
        "e2e-person-withdraw.txt",
        &format!("{PERSON_PR_MARK}withdraw ({branch})"),
        "Scripted end-to-end person pull request for withdrawal during active work.",
    );

    // Tell the scripted worker to hold open while running so we can withdraw mid-flight.
    std::fs::write(setup.dir.join(format!("m/hold-pr-{pr_number}")), b"hold").unwrap();

    // Even with `gitoodo:care-merge`, withdrawal must stop the worker and prevent any merge.
    post_status(
        api,
        &initial_sha,
        "failure",
        "failing check before withdrawal",
    );
    let care_merge_label =
        api.ensure_label(gitoodo_core::orchestration::catalog::CARE_MERGE, "#0ea5e9");
    let (status, _) = api.call(
        "POST",
        &api.repo_path(&format!("/issues/{pr_number}/labels")),
        Some(&json!({ "labels": [care_merge_label] })),
    );
    assert_eq!(status, 200, "adding gitoodo:care-merge label to person PR");

    guard.daemons.push(start(setup, c, "dispatcher", false));

    // 1. Wait until the care worker is actively running on this PR.
    let running_marker = setup.dir.join(format!("m/care-running-{pr_number}"));
    let worker_pid = wait_for("care worker actively running on withdrawal PR", 240, || {
        let text = std::fs::read_to_string(&running_marker).ok()?;
        text.trim().parse::<u32>().ok()
    });

    // 2. Withdraw the care order while the worker is running.
    let (status, _) = api.call(
        "DELETE",
        &api.repo_path(&format!("/issues/{pr_number}/labels/{care_merge_label}")),
        None,
    );
    assert!(
        status == 200 || status == 204,
        "removing care label answered {status}"
    );

    // 3. Wait for the dispatcher to detect the withdrawal and stop the running worker.
    let log_path = setup.state.join("logs/dispatcher.jsonl");
    wait_for("dispatcher stops withdrawn care worker", 120, || {
        let text = std::fs::read_to_string(&log_path).ok()?;
        log_shows_care_event(&text, "care.ended", pr_number, true).then_some(())
    });
    wait_for("withdrawn care worker process exited", 30, || {
        (!process_alive(worker_pid)).then_some(())
    });

    // 4. Report green checks and wait across dispatcher ticks to prove no commit or merge follows.
    post_status(api, &initial_sha, "success", "green after withdrawal");
    sleep_within_deadline(
        "waiting across dispatcher ticks after person PR withdrawal",
        Duration::from_secs(15),
    );

    assert!(
        !setup
            .dir
            .join(format!("m/care-leaked-{pr_number}"))
            .exists(),
        "withdrawn care worker must never complete its commit/push"
    );
    let pr_after = api.get(&api.repo_path(&format!("/pulls/{pr_number}")));
    assert_eq!(
        pr_after["head"]["sha"].as_str(),
        Some(initial_sha.as_str()),
        "withdrawn person PR head must not change"
    );
    assert_eq!(
        pr_after["state"].as_str(),
        Some("open"),
        "withdrawn person PR must remain open"
    );
    assert_eq!(
        pr_after["merged"], false,
        "withdrawn person PR must not be merged"
    );
    let on_base = api.call(
        "GET",
        &api.repo_path(&format!(
            "/contents/e2e-person-withdraw.txt?ref={}",
            setup.base
        )),
        None,
    );
    assert_eq!(
        on_base.0, 404,
        "withdrawn person PR file must not reach the base branch"
    );

    guard.stop_daemons();
}

fn method_of(name: &str) -> gitoodo_core::model::MergeMethod {
    use gitoodo_core::model::MergeMethod::{FastForward, Merge, Rebase, Squash};
    match name {
        "merge" => Merge,
        "squash" => Squash,
        "rebase" => Rebase,
        "fast-forward-only" => FastForward,
        other => panic!("unknown merge style {other}"),
    }
}

#[test]
fn orchestrator_against_a_real_forge() {
    let single_main = std::env::var("GITOODO_E2E_SINGLE_MAIN").as_deref() == Ok("1");
    let Some(c) = creds() else {
        // The lab CI sets this: there a missing credential is a broken job, not a skip.
        assert!(
            !single_main && std::env::var_os("GITOODO_E2E_REQUIRED").is_none(),
            "GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN are required for this run"
        );
        eprintln!("e2e_forge skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set");
        return;
    };
    if single_main {
        assert!(
            std::env::var("GITOODO_E2E_REPO").is_ok_and(|repo| !repo.trim().is_empty()),
            "set GITOODO_E2E_REPO explicitly for a run that merges into main"
        );
    }
    let api = Api::new(c.url.clone(), c.token.clone(), c.repo.clone());
    let host_checkout = host_checkout_state();
    // Short path: the daemon sockets live below it. `TMPDIR` when it is short (a CI runner
    // empties it after the job, also after a kill), else `/tmp`.
    let tmp = std::env::temp_dir();
    let tmp = if tmp.as_os_str().len() <= 32 {
        tmp
    } else {
        PathBuf::from("/tmp")
    };
    let temp_dir = tempfile::Builder::new()
        .prefix("ge")
        .disable_cleanup(std::env::var_os("GITOODO_E2E_KEEP_DIR").is_some())
        .tempdir_in(tmp)
        .unwrap();
    let dir = temp_dir.path().to_path_buf();
    let run = dir.file_name().unwrap().to_string_lossy().to_lowercase();
    let ticket = format!("{}-{run}", unix_now());

    // Declared first so it drops last: guards queue wait, the run itself, and all cleanup drops.
    let watchdog = Watchdog::start_for_run(
        dir.clone(),
        c.token.clone(),
        Arc::clone(run_registry()),
        queue_limit_secs(),
    );

    // The heartbeat comes first: while it beats, a run that starts later waits for this one
    // instead of sweeping it away. Then this run waits for the live runs before it; its own time
    // limit starts only after that.
    let heartbeat = Heartbeat::start(&api, &ticket);
    wait_for_earlier_runs(&api, &ticket);
    watchdog.begin_run(deadline(), time_limit_secs());
    let repo = api.get(&api.repo_path(""));
    let default_branch = repo["default_branch"].as_str().unwrap().to_owned();

    let base_branch = if single_main {
        assert_eq!(default_branch, "main", "single-main forge default branch");
        assert_eq!(
            api.branches(),
            BTreeSet::from(["main".to_owned()]),
            "single-main requires a test repository with exactly one branch"
        );
        None
    } else {
        let name = format!("{BASE_PREFIX}{ticket}");
        let (status, _) = api.call(
            "POST",
            &api.repo_path("/branches"),
            Some(&json!({ "new_branch_name": name, "old_branch_name": default_branch })),
        );
        assert_eq!(status, 201, "base branch creation");
        Some(BaseBranch {
            api: api.clone(),
            name,
        })
    };
    let base = base_branch
        .as_ref()
        .map_or(default_branch, |branch| branch.name.clone());
    sweep_earlier_runs(&api, &base);
    let issues_before = api.issue_numbers();
    let mut guard = Cleanup {
        api: api.clone(),
        daemons: Vec::new(),
        labels_of_before: issues_before
            .iter()
            .map(|n| (*n, api.issue_labels(*n)))
            .collect(),
        issues_before,
        labels_before: api.label_names(),
        branches_before: api.branches(),
        dir: dir.clone(),
    };

    // Hold every issue that existed before the run with `extern` (waits for something outside
    // the project: never dispatched, and the classifier leaves the label alone, unlike
    // `blocked`), so only the run's
    // own issues are dispatched. The guard restores the original labels, and deletes the labels
    // again if the run had to create them. Issues held here also get `e2e-held`, so the next run
    // can release them if this one is killed before its guard runs.
    {
        let hold = api.ensure_label("extern", "#e99695");
        let mark = api.ensure_label(HOLD_MARK, "#94a3b8");
        for (number, names) in &guard.labels_of_before {
            if names.contains("extern") {
                continue;
            }
            let (status, _) = api.call(
                "POST",
                &api.repo_path(&format!("/issues/{number}/labels")),
                Some(&json!({ "labels": [hold, mark] })),
            );
            assert_eq!(status, 200, "holding issue {number}");
        }
    }

    // Which merge styles the repo allows, as the forge reports them.
    let mut styles: Vec<&str> = [
        ("allow_merge_commits", "merge"),
        ("allow_squash_merge", "squash"),
        ("allow_rebase", "rebase"),
        ("allow_fast_forward_only_merge", "fast-forward-only"),
    ]
    .into_iter()
    .filter(|(flag, _)| repo[*flag] == true)
    .map(|(_, name)| name)
    .collect();
    assert!(!styles.is_empty(), "the e2e repo allows no merge style");
    if single_main {
        styles.truncate(1);
    }

    let login = api.get("/user")["login"].as_str().unwrap().to_owned();
    let setup = Setup {
        config: dir.join("c"),
        state: dir.join("s"),
        worker: dir.join("worker.sh"),
        login,
        base: base.clone(),
        use_default_branch: single_main,
        dir: dir.clone(),
        clone_root: dir.join("r"),
    };
    for sub in ["c", "s", "m", "w", "r"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }

    // Settings: one Gitea account whose token comes from the service environment.
    {
        use gitoodo_core::model::ForgeKind;
        use gitoodo_core::store::settings::{AccountConfig, Settings, save_settings};
        let settings = Settings {
            accounts: vec![AccountConfig {
                id: ACCOUNT.to_owned(),
                kind: ForgeKind::Gitea,
                label: "e2e".to_owned(),
                base_url: c.url.clone(),
                login: setup.login.clone(),
            }],
            // Only the test repo: without a dashboard view the classifier reads every repo the
            // token sees. The CI account sees dozens, which stretched its polls to minutes and
            // let the waits below run out (lab run 969: ready only after 3.5 min).
            views: vec![gitoodo_core::store::views::ViewConfig::agent_dashboard(
                "e2e", "e2e",
            )],
            ..Settings::default()
        };
        save_settings(&setup.config, &settings).unwrap();
    }

    // Local clone below clone_root, authenticated through an askpass helper (token via env).
    let askpass = dir.join("askpass.sh");
    script(
        &askpass,
        "#!/bin/sh\ncase \"$1\" in Username*) printf '%s' \"$E2E_USER\";; *) printf '%s' \"$E2E_TOKEN\";; esac\n",
    );
    let repo_name = c.repo.rsplit('/').next().unwrap();
    let clone_url = format!("{}/{}.git", c.url, c.repo);
    git(
        &dir.join("r"),
        &askpass,
        &c.token,
        &["clone", "-q", &clone_url, repo_name],
    );

    // The scripted worker: handles both issue runs (commit, ask once, then open PR) and
    // person-PR care runs (repair commit under the injected write-account identity, or hold open
    // when testing mid-flight withdrawal).
    script(
        &setup.worker,
        &r#"#!/bin/sh
exec >>"@DIR@/worker.log" 2>&1
# The dispatcher also starts the configured Claude Code program outside any work: `auth status`
# from its usage poll, `--version` from probes. Answer those like a signed-in Claude Code and
# touch nothing (a run on 2026-11-30 committed into the checkout the test ran from).
case "$1" in
  --version) echo '0.0.0 (gitoodo e2e worker)'; exit 0 ;;
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
# Never touch git without the work's context or outside this run's folder.
if [ -z "$GITOODO_ISSUE$GITOODO_WORK" ]; then
  echo "e2e worker: refusing, started without GITOODO_ISSUE/GITOODO_WORK (args: $*)"
  touch "@DIR@/m/worker-without-context"
  exit 64
fi
case "$(pwd -P)/" in
  "@ROOT@"/*) ;;
  *)
    echo "e2e worker: refusing, working folder $(pwd -P) is outside the run folder @ROOT@"
    touch "@DIR@/m/worker-outside-run"
    exit 64
    ;;
esac
set -ex
export GITOODO_CONFIG_DIR="@DIR@/c" GITOODO_STATE_DIR="@DIR@/s"
if [ -n "$GITOODO_SATELLITE" ]; then
  export GITOODO_CONFIG_DIR="@DIR@/sat/c" GITOODO_STATE_DIR="@DIR@/sat/s"
fi
case "$GITOODO_WORK" in
  *!*)
    pr="${GITOODO_WORK##*!}"
    if [ -f "@DIR@/m/hold-pr-$pr" ]; then
      printf '%s' "$$" > "@DIR@/m/care-running-$pr"
      i=0
      while [ "$i" -lt 90 ]; do
        sleep 1
        i=$((i + 1))
      done
      echo "leaked after withdrawal for !$pr" > "e2e-care-leak-$pr.txt"
      git add "e2e-care-leak-$pr.txt"
      git commit -q -m "e2e: unexpected commit after withdrawal for !$pr"
      "@EXE@" worker pr || true
      touch "@DIR@/m/care-leaked-$pr"
      exit 0
    fi
    echo "e2e care repair for !$pr" > "e2e-care-fix-$pr.txt"
    git add "e2e-care-fix-$pr.txt"
    git commit -q -m "e2e: care repair for !$pr"
    "@EXE@" worker pr
    exit 0
    ;;
esac
n="${GITOODO_ISSUE##*#}"
marker="@DIR@/m/ran-$n"
if [ ! -f "$marker" ]; then
  pwd -P > "$marker"
  echo "e2e change for issue $n" > "e2e-$n.txt"
  git add "e2e-$n.txt"
  git -c user.name=e2e -c user.email=e2e@example.invalid commit -q -m "e2e: change for #$n"
  printf '%s' "{\"id\":\"e2e-$n\",\"to\":\"@LOGIN@\",\"context\":[\"The scripted end-to-end worker committed its change for issue $n.\",\"It waits for this answer before it opens the pull request.\"],\"questions\":[{\"text\":\"Proceed?\",\"kind\":\"yesno\",\"recommendation\":\"yes\"}]}" | "@EXE@" ask || touch "@DIR@/m/ask-failed-$n"
  exit 0
fi
"@EXE@" worker pr --title "e2e: change for #$n" --body "scripted e2e change"
"#
        .replace("@DIR@", &dir.display().to_string())
        .replace("@ROOT@", &dir.canonicalize().unwrap().display().to_string())
        .replace("@LOGIN@", &setup.login)
        .replace("@EXE@", EXE),
    );

    stub_agent(&dir);

    for name in &styles {
        run_flow(&api, &mut guard, &setup, &c, method_of(name), name, false);
    }

    if single_main {
        let issues_before = guard.issues_before.clone();
        drop(guard);
        assert_eq!(
            api.issue_numbers(),
            issues_before,
            "test issue or PR left behind"
        );
        assert_eq!(api.branches(), BTreeSet::from([base]), "only main remains");
        drop(heartbeat);
        assert!(
            !api.label_names().contains(&format!("{RUN_PREFIX}{ticket}")),
            "heartbeat label left behind"
        );
        assert_eq!(
            host_checkout_state(),
            host_checkout,
            "host checkout changed"
        );
        return;
    }

    // Satellite round (one merge style suffices): the worker runs on a satellite with its own
    // state and no forge token; the pull request is opened through the main host (#570, #582).
    // The satellite's clone has a local mirror as `origin`, so it never needs credentials.
    {
        let mirror = dir.join("mirror.git");
        git(
            &dir,
            &askpass,
            &c.token,
            &[
                "clone",
                "-q",
                "--mirror",
                &clone_url,
                mirror.to_str().unwrap(),
            ],
        );
        std::fs::create_dir_all(dir.join("sr")).unwrap();
        git(
            &dir.join("sr"),
            &askpass,
            &c.token,
            &["clone", "-q", mirror.to_str().unwrap(), repo_name],
        );
        let sat_setup = Setup {
            config: setup.config.clone(),
            state: setup.state.clone(),
            worker: setup.worker.clone(),
            login: setup.login.clone(),
            base: setup.base.clone(),
            use_default_branch: false,
            dir: dir.clone(),
            clone_root: dir.join("sr"),
        };
        std::fs::remove_dir_all(dir.join("s")).ok();
        std::fs::create_dir_all(dir.join("s")).unwrap();
        run_flow(
            &api,
            &mut guard,
            &sat_setup,
            &c,
            method_of(styles[0]),
            styles[0],
            true,
        );
    }

    // Person-PR care rounds (#2374, #2379): handover + repair on the same branch under the
    // write-account identity without auto-merge, followed by mid-flight withdrawal.
    let care_branch = format!("{PERSON_BRANCH_PREFIX}care-{run}");
    let withdraw_branch = format!("{PERSON_BRANCH_PREFIX}withdraw-{run}");
    run_person_care_flow(
        &api,
        &mut guard,
        &setup,
        &c,
        &askpass,
        method_of(styles[0]),
        &care_branch,
    );
    run_person_withdrawal_flow(
        &api,
        &mut guard,
        &setup,
        &c,
        &askpass,
        method_of(styles[0]),
        &withdraw_branch,
    );

    drop(guard);
    drop(base_branch);
    drop(heartbeat);

    // The repo is as it was: no run branch, no person-PR branch, no heartbeat of this run
    // (those of runs waiting behind this one may exist).
    let after = api.branches();
    assert!(!after.contains(&base), "base branch left behind");
    assert!(
        !after.contains(&care_branch),
        "person care branch left behind"
    );
    assert!(
        !after.contains(&withdraw_branch),
        "person withdrawal branch left behind"
    );
    assert!(
        !api.label_names().contains(&format!("{RUN_PREFIX}{ticket}")),
        "heartbeat label left behind"
    );
    assert_eq!(
        host_checkout_state(),
        host_checkout,
        "the run changed the checkout it was started from (a commit or an e2e-* file there); \
         a process of the run worked outside its run folder"
    );
    drop(watchdog);
}

#[test]
fn verify_care_commit_identity_accepts_write_account_and_rejects_person() {
    let expected = gitoodo_core::care_order::book::identity(
        gitoodo_core::model::ForgeKind::Gitea,
        "http://forge.local:3300",
        "gitoodo-worker",
    );
    let good = json!({
        "commit": {
            "author": { "name": expected.name, "email": expected.email },
            "committer": { "name": expected.name, "email": expected.email },
        }
    });
    assert!(verify_care_commit_identity(&good, &expected).is_ok());

    let person_author = json!({
        "commit": {
            "author": { "name": PERSON_AUTHOR_NAME, "email": PERSON_AUTHOR_EMAIL },
            "committer": { "name": expected.name, "email": expected.email },
        }
    });
    assert!(verify_care_commit_identity(&person_author, &expected).is_err());

    let wrong_committer = json!({
        "commit": {
            "author": { "name": expected.name, "email": expected.email },
            "committer": { "name": "other", "email": "other@example.invalid" },
        }
    });
    assert!(verify_care_commit_identity(&wrong_committer, &expected).is_err());
}

#[test]
fn sweep_helpers_match_person_pr_and_branch_leftovers() {
    let person_pr = json!({
        "title": format!("{PERSON_PR_MARK}care (e2e-person-care-abc)"),
        "body": "handover",
        "pull_request": {},
    });
    let worker_pr = json!({
        "title": format!("{PR_MARK}42"),
        "body": "change",
        "pull_request": {},
    });
    let unrelated_pr = json!({
        "title": "feat: real human PR",
        "body": "keep me",
        "pull_request": {},
    });
    assert!(is_e2e_leftover_item(&person_pr));
    assert!(is_e2e_leftover_item(&worker_pr));
    assert!(!is_e2e_leftover_item(&unrelated_pr));

    let live = BTreeSet::from(["100-live".to_owned()]);
    let swept = BTreeSet::from([42_u64]);
    assert!(is_e2e_leftover_branch(
        "e2e-person-care-abc",
        "e2e-base-200-own",
        &live,
        &swept
    ));
    assert!(is_e2e_leftover_branch(
        "e2e-person-withdraw-abc",
        "e2e-base-200-own",
        &live,
        &swept
    ));
    assert!(!is_e2e_leftover_branch(
        "feature/unrelated",
        "e2e-base-200-own",
        &live,
        &swept
    ));
    assert!(!is_e2e_leftover_branch(
        "e2e-base-100-live",
        "e2e-base-200-own",
        &live,
        &swept
    ));
}

#[test]
fn care_event_log_matcher_checks_pull_and_stopped_worker() {
    let log = concat!(
        "not json\n",
        "{\"v\":2,\"event\":\"care.ended\",\"ctx\":{\"pull\":11,\"stopped_worker\":false}}\n",
        "{\"v\":2,\"event\":\"care.ended\",\"ctx\":{\"pull\":12,\"stopped_worker\":true}}\n",
        // Top-level fields are not where the dispatcher writes them.
        "{\"event\":\"care.ended\",\"pull\":13,\"stopped_worker\":true}\n",
    );
    assert!(log_shows_care_event(log, "care.ended", 12, true));
    assert!(!log_shows_care_event(log, "care.ended", 11, true));
    assert!(log_shows_care_event(log, "care.ended", 11, false));
    assert!(!log_shows_care_event(log, "care.ended", 99, true));
    assert!(!log_shows_care_event(log, "care.ended", 13, false));
}

#[test]
fn watchdog_aborts_hung_run_past_time_limit_and_prints_process_logs() {
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop_server = Arc::new(AtomicBool::new(false));
    let held_connections = Arc::new(Mutex::new(Vec::new()));
    let server_stop = Arc::clone(&stop_server);
    let held = Arc::clone(&held_connections);

    let server = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        while !server_stop.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            };
            let held = Arc::clone(&held);
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = [0_u8; 4096];
                let mut req = Vec::new();
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let head = String::from_utf8_lossy(&req);
                let first_line = head.lines().next().unwrap_or_default();
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or_default();
                let raw_path = parts.next().unwrap_or_default();
                let path = raw_path.split('?').next().unwrap_or(raw_path);

                // Stall forever on issue creation after classifier and dispatcher have started.
                if method == "POST" && path.ends_with("/issues") {
                    held.lock().unwrap().push(stream);
                    return;
                }

                let (status, content_type, body) = match (method, path) {
                    ("POST", p) if p.ends_with("/labels") => {
                        ("201 Created", "application/json", r#"{"id":1}"#)
                    }
                    ("POST", p) if p.ends_with("/branches") => {
                        ("201 Created", "application/json", "{}")
                    }
                    ("GET", "/api/v1/user") => ("200 OK", "application/json", r#"{"login":"e2e"}"#),
                    ("GET", "/api/v1/repos/silvio/gitoodo-e2e") => (
                        "200 OK",
                        "application/json",
                        r#"{"id":1,"full_name":"silvio/gitoodo-e2e","default_branch":"dev","allow_merge_commits":true}"#,
                    ),
                    ("GET", p) if p.ends_with("/info/refs") => ("200 OK", "text/plain", ""),
                    ("GET", p) if p.ends_with("/HEAD") => {
                        ("200 OK", "text/plain", "ref: refs/heads/dev\n")
                    }
                    _ => ("200 OK", "application/json", "[]"),
                };
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            });
        }
    });

    let fake_token = "secret-e2e-watchdog-token";
    let tmp_home = tempfile::tempdir().unwrap();
    // Short temp root (`<= 32` chars) so `orchestrator_against_a_real_forge` places its `ge*`
    // run folder inside it, letting us verify the watchdog removed the run folder too.
    let short_tmp = tempfile::Builder::new()
        .prefix("gt")
        .tempdir_in("/tmp")
        .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "orchestrator_against_a_real_forge",
            "--nocapture",
        ])
        .env("GITOODO_E2E_FORGEJO_URL", format!("http://{addr}"))
        .env("GITOODO_E2E_FORGEJO_TOKEN", fake_token)
        .env("GITOODO_E2E_TIME_LIMIT_SECS", "5")
        .env("GITOODO_E2E_QUEUE_LIMIT_SECS", "5")
        // Keep the per-call HTTP timeout well above the 5s overall limit so this specifically
        // proves the watchdog interrupts a hung in-flight request after the daemons have logged.
        .env("GITOODO_E2E_HTTP_TIMEOUT_SECS", "30")
        .env("HOME", tmp_home.path())
        .env("TMPDIR", short_tmp.path())
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let pgid = i32::try_from(child.id()).unwrap();
    let out_reader = spawn_stdout_reader(child.stdout.take().unwrap());
    let err_reader = spawn_stderr_reader(child.stderr.take().unwrap());

    let exit_status = wait_reap(&mut child, Duration::from_secs(12));
    if exit_status.is_none() {
        kill_pgid(pgid);
        let _ = child.wait();
    }
    stop_server.store(true, Ordering::Relaxed);
    drop(held_connections);
    let _ = server.join();

    let stdout = String::from_utf8_lossy(&out_reader.join().unwrap()).into_owned();
    let stderr = String::from_utf8_lossy(&err_reader.join().unwrap()).into_owned();
    let combined = format!("{stdout}\n{stderr}");

    let status = exit_status.unwrap_or_else(|| {
        panic!(
            "orchestrator_against_a_real_forge hung past GITOODO_E2E_TIME_LIMIT_SECS=5:\n{combined}"
        )
    });
    assert!(
        !status.success(),
        "hung run must fail, got {status}:\n{combined}"
    );
    assert!(
        combined.contains("overall time limit of 5s (GITOODO_E2E_TIME_LIMIT_SECS) exceeded"),
        "abort output must contain clear watchdog limit message:\n{combined}"
    );
    for section in [
        "--- dispatcher stderr (tail) ---",
        "--- dispatcher log (tail) ---",
        "--- classifier stderr (tail) ---",
        "--- classifier log (tail) ---",
        "--- worker stderr (tail) ---",
    ] {
        assert!(
            combined.contains(section),
            "abort output missing `{section}`:\n{combined}"
        );
    }
    assert!(
        combined.contains("classifier.started") || combined.contains("service.started"),
        "abort output must include real daemon log lines:\n{combined}"
    );
    assert!(
        !combined.contains(fake_token),
        "abort output must never contain the forge token"
    );
    let leftover_ge_dirs = std::fs::read_dir(short_tmp.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("ge"))
        .count();
    assert_eq!(
        leftover_ge_dirs, 0,
        "watchdog must clean up the temporary ge* run folder"
    );
}

#[test]
fn http_call_times_out_when_server_stalls() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (_stream, _) = listener.accept().unwrap();
        let _ = release_rx.recv();
    });

    let api = Api {
        url: format!("http://{addr}"),
        token: "test-token".to_owned(),
        repo: "o/r".to_owned(),
        timeout: Duration::from_secs(1),
    };
    let start = Instant::now();
    let (status, body) = api.call("GET", "/repos/o/r", None);
    let elapsed = start.elapsed();

    let _ = release_tx.send(());
    let _ = server.join();

    assert_eq!(status, 0);
    assert_eq!(body, Value::Null);
    assert!(
        elapsed < Duration::from_secs(5),
        "HTTP call must time out promptly, took {elapsed:?}"
    );
}

#[test]
fn git_call_times_out_when_remote_stalls() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (_stream, _) = listener.accept().unwrap();
        let _ = release_rx.recv();
    });

    let tmp = tempfile::tempdir().unwrap();
    let askpass = tmp.path().join("askpass.sh");
    script(&askpass, "#!/bin/sh\nprintf '%s' \"$E2E_TOKEN\"\n");
    let url = format!("http://{addr}/o/r.git");

    let start = Instant::now();
    let err = git_with_timeout(
        tmp.path(),
        &askpass,
        "test-token",
        &["clone", "-q", &url, "checkout"],
        Duration::from_secs(1),
    )
    .unwrap_err();
    let elapsed = start.elapsed();

    let _ = release_tx.send(());
    let _ = server.join();

    // With a one-second bound git's own stall limit (`http.lowSpeedTime`, also one second here)
    // can end the clone first; either way it ends promptly, which is what counts.
    assert!(
        err.contains("git clone timed out after 1s") || err.contains("git clone failed"),
        "expected git timeout error, got: {err}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "git call must time out promptly, took {elapsed:?}"
    );
}

#[test]
fn watchdog_report_formats_clear_message_tails_logs_and_redacts_token() {
    use std::fmt::Write as _;

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("s/logs")).unwrap();

    let token = "tok-super-secret-value";
    let mut worker_lines = String::new();
    for i in 1..=50 {
        let _ = writeln!(worker_lines, "worker line {i}");
    }
    let _ = writeln!(worker_lines, "accidental leak {token}");
    std::fs::write(dir.join("worker.log"), worker_lines).unwrap();
    std::fs::write(dir.join("dispatcher.log"), "dispatcher stderr tail\n").unwrap();
    std::fs::write(dir.join("classifier.log"), "classifier stderr tail\n").unwrap();
    std::fs::write(
        dir.join("s/logs/dispatcher.jsonl"),
        concat!(
            "{\"level\":\"debug\",\"msg\":\"noise\"}\n",
            "{\"level\":\"info\",\"msg\":\"forge request\"}\n",
            "{\"level\":\"info\",\"event\":\"dispatch.started\",\"msg\":\"dispatcher ready\"}\n",
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("s/logs/classifier.jsonl"),
        "{\"level\":\"info\",\"event\":\"classifier.started\",\"msg\":\"classifier ready\"}\n",
    )
    .unwrap();

    let report = format_watchdog_abort(
        dir,
        "GITOODO_E2E_TIME_LIMIT_SECS",
        1800,
        "test run",
        "HTTP POST /repos/o/r/issues",
        Some(token),
    );

    assert!(report.contains("overall time limit of 1800s (GITOODO_E2E_TIME_LIMIT_SECS) exceeded"));
    assert!(report.contains("last activity: HTTP POST /repos/o/r/issues"));
    assert!(report.contains("dispatcher stderr tail"));
    assert!(report.contains("classifier stderr tail"));
    assert!(report.contains("dispatch.started"));
    assert!(report.contains("classifier.started"));
    assert!(!report.contains("\"level\":\"debug\""));
    assert!(!report.contains("\"msg\":\"forge request\""));
    // Tail keeps only the last 40 lines of worker.log (51 total -> lines 1..=11 dropped).
    assert!(!report.contains("worker line 1\n"));
    assert!(report.contains("worker line 50"));
    assert!(!report.contains(token));
    assert!(report.contains("accidental leak ***"));
}
