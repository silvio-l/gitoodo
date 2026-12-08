//! Processes the app starts stop with it (#600), and a classifier service waits for the lock the
//! app's own classifier holds instead of exiting into a restart loop (#593).
//!
//! Every process runs in its own temporary `HOME`, config and state folder: nothing here may see
//! or touch an installed Gitoodo (its folders, locks, sockets or service registrations).

#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "test helper, a panic is the failure")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    done()
}

/// Temporary home, config and state folders of one test.
struct Isolated {
    home: tempfile::TempDir,
    config: tempfile::TempDir,
    state: tempfile::TempDir,
}

impl Isolated {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            config: tempfile::tempdir().unwrap(),
            state: tempfile::tempdir().unwrap(),
        }
    }

    /// `command` with only these folders, no service or app markers from the outside.
    fn apply<'a>(&self, command: &'a mut Command) -> &'a mut Command {
        command
            .env("HOME", self.home.path())
            .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
            .env("GITOODO_CONFIG_DIR", self.config.path())
            .env("GITOODO_STATE_DIR", self.state.path())
            .env_remove("GITOODO_LOG_DIR")
            .env_remove("GITOODO_BIN_DIR")
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_STATE_HOME")
            .env_remove("XDG_DATA_HOME")
    }

    fn logs(&self) -> PathBuf {
        self.state.path().join("logs")
    }
}

/// All service JSONL logs in `dir`, concatenated.
fn read_logs(dir: &Path) -> String {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap_or_default())
        .collect()
}

fn event(name: &str) -> String {
    format!(r#""event":"{name}""#)
}

/// The "app" is a shell that starts the classifier like the app does (its own pid in
/// `GITOODO_PARENT_PID`), prints the child's pid and quits after `app_lives`. Asserts the
/// classifier stops on its own.
fn classifier_stops_with_the_app(app_lives: &str) {
    let dirs = Isolated::new();
    let script = format!(
        r#"GITOODO_PARENT_PID=$$ "$BIN" classifier >/dev/null 2>&1 & echo $!; {app_lives}"#
    );
    let out = dirs
        .apply(Command::new("sh").arg("-c").arg(script))
        .env("BIN", env!("CARGO_BIN_EXE_gitoodo"))
        .env_remove("GITOODO_SERVICE")
        .output()
        .unwrap();
    let pid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    assert!(!pid.is_empty(), "no child pid: {out:?}");
    let gone = wait_until(Duration::from_secs(15), || !alive(&pid));
    if !gone {
        Command::new("kill").arg(&pid).status().ok();
    }
    let logs = read_logs(&dirs.logs());
    assert!(
        gone,
        "the classifier outlived the app that started it: {logs}"
    );
    assert!(
        !logs.contains(&event("classifier.handover")),
        "an isolated classifier handed over to a service: {logs}"
    );
}

#[test]
fn a_classifier_the_app_started_stops_when_the_app_is_gone() {
    classifier_stops_with_the_app("sleep 1");
}

#[test]
fn a_classifier_stops_when_the_app_quit_while_it_was_starting() {
    classifier_stops_with_the_app("exit 0");
}

#[test]
fn a_classifier_service_waits_for_the_lock_and_takes_over() {
    let dirs = Isolated::new();
    let log = dirs.state.path().join("service.stderr");
    let spawn = |service: bool, stderr: Stdio| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_gitoodo"));
        dirs.apply(command.arg("classifier"))
            .env_remove("GITOODO_PARENT_PID")
            .stdout(Stdio::null())
            .stderr(stderr);
        if service {
            command.env("GITOODO_SERVICE", "1");
        } else {
            command.env_remove("GITOODO_SERVICE");
        }
        command.spawn().unwrap()
    };
    // The service logs to its own JSONL file in `<state>/logs` (#749); the owner holds
    // `classifier.jsonl`, so the service writes `classifier-<pid>.jsonl`.
    let logs = || read_logs(&dirs.logs());
    let mut owner = spawn(false, Stdio::null());
    // The owner holds the lock once it listens; a slow start must not let the service win.
    let owner_ready = wait_until(Duration::from_secs(15), || {
        logs().contains(&event("classifier.started"))
    });
    let mut service = spawn(true, std::fs::File::create(&log).unwrap().into());
    let told_waiting = owner_ready
        && wait_until(Duration::from_secs(15), || {
            logs().contains(&event("classifier.lock_wait"))
        });
    let waiting = service.try_wait().unwrap().is_none();
    owner.kill().unwrap();
    owner.wait().unwrap();
    let took_over = wait_until(Duration::from_secs(15), || {
        logs().contains(&event("classifier.lock_taken"))
    });
    let still_running = service.try_wait().unwrap().is_none();
    service.kill().ok();
    service.wait().ok();
    let text = format!(
        "{}{}",
        std::fs::read_to_string(&log).unwrap_or_default(),
        logs()
    );
    assert!(owner_ready, "the app's classifier did not start: {text}");
    assert!(
        told_waiting,
        "the service did not wait for the lock: {text}"
    );
    assert!(
        waiting,
        "the service exited while the lock was held: {text}"
    );
    assert!(took_over, "the service did not take over the lock: {text}");
    assert!(
        still_running,
        "the service stopped after taking over: {text}"
    );
}
