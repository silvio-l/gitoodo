//! Windows: a classifier the app started stops with the app (#1331), as on Unix (#600, see
//! `app_children.rs`). Windows re-parents nothing, so the child watches the app's process itself.
//!
//! Every process runs with its own config and state folder and its own pipe name (`USERNAME`):
//! nothing here may see or touch an installed Gitoodo.

#![cfg(windows)]
#![expect(clippy::unwrap_used, reason = "test helper, a panic is the failure")]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn alive(pid: &str) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .stderr(Stdio::null())
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    done()
}

/// The "app" is a PowerShell that starts the classifier with its own pid in
/// `GITOODO_PARENT_PID`, writes the child's pid to a file and quits after `app_lives`.
/// Asserts the classifier stops on its own within 5 s of the app's end (the issue's check).
fn classifier_stops_with_the_app(name: &str, app_lives: &str) {
    let config = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let pid_file = state.path().join("child.pid");
    let script = format!(
        "$env:GITOODO_PARENT_PID = $PID; \
         $p = Start-Process -FilePath $env:BIN -ArgumentList 'classifier' -NoNewWindow -PassThru \
           -RedirectStandardOutput (Join-Path $env:GITOODO_STATE_DIR 'out.txt') \
           -RedirectStandardError (Join-Path $env:GITOODO_STATE_DIR 'err.txt'); \
         Set-Content -Path $env:PID_FILE -Value $p.Id; {app_lives}"
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env("BIN", env!("CARGO_BIN_EXE_gitoodo"))
        .env("PID_FILE", &pid_file)
        .env("USERNAME", format!("gitoodo-test-1331-{name}"))
        .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
        .env("GITOODO_CONFIG_DIR", config.path())
        .env("GITOODO_STATE_DIR", state.path())
        .env_remove("GITOODO_LOG_DIR")
        .env_remove("GITOODO_BIN_DIR")
        .env_remove("GITOODO_SERVICE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "the app shell failed: {status:?}");
    let pid = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .to_owned();
    assert!(!pid.is_empty(), "no child pid");
    let gone = wait_until(Duration::from_secs(5), || !alive(&pid));
    if !gone {
        Command::new("taskkill")
            .args(["/F", "/PID", &pid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok();
    }
    let logs = std::fs::read_to_string(state.path().join("logs").join("classifier.jsonl"))
        .unwrap_or_default();
    assert!(
        gone,
        "the classifier outlived the app that started it: {logs}"
    );
}

#[test]
fn a_classifier_the_app_started_stops_when_the_app_is_gone() {
    classifier_stops_with_the_app("lives", "Start-Sleep -Seconds 3");
}

#[test]
fn a_classifier_stops_when_the_app_quit_while_it_was_starting() {
    classifier_stops_with_the_app("quits", "exit 0");
}
