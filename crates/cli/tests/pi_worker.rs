//! Live progress and exit status at the Pi worker's CLI boundary.
#![cfg(unix)]

use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::Command;

#[tokio::test]
async fn progress_is_visible_while_pi_waits_and_before_the_tool_finishes() {
    let dir = tempfile::tempdir().unwrap();
    // The child only emits an event after the test has seen the initial wait message.
    let script = r#"
        test "$1 $2" = "--mode rpc" || exit 2
        read -r prompt || exit 3
        case "$prompt" in *'"type":"prompt"'*) ;; *) exit 4 ;; esac
        case "$prompt" in *'"message":"task"'*) ;; *) exit 5 ;; esac
        while test ! -f ready; do sleep 0.05; done
        echo '{"type":"tool_execution_start","toolName":"read","args":{"path":"private"}}'
        while test ! -f finish; do sleep 0.05; done
        exit 7
    "#;
    let mut worker = Command::new(env!("CARGO_BIN_EXE_gitoodo"))
        .args(["pi-run", "--", "sh", "-c", script, "stub", "--", "task"])
        .current_dir(dir.path())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(worker.stdout.take().unwrap()).lines();
    tokio::time::timeout(Duration::from_secs(10), async {
        let wait = lines.next_line().await.unwrap().unwrap();
        assert!(wait.contains("\x1b]7501;state=working\x1b\\"), "{wait:?}");
        assert!(wait.contains("waiting for the model"), "{wait}");
        std::fs::write(dir.path().join("ready"), "").unwrap();
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some(""));
        assert_eq!(lines.next_line().await.unwrap().as_deref(), Some("▸ read"));
        assert!(worker.try_wait().unwrap().is_none());
        std::fs::write(dir.path().join("finish"), "").unwrap();
        assert_eq!(worker.wait().await.unwrap().code(), Some(7));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn the_final_turn_determines_success_when_pi_json_mode_exits_zero() {
    for (reason, success) in [("aborted", false), ("length", false), ("stop", true)] {
        let script = r#"
            echo '{"type":"agent_end","messages":[{"role":"assistant","stopReason":"error"}]}'
            printf '{"type":"agent_end","messages":[{"role":"assistant","stopReason":"%s"}]}\n' "$0"
        "#;
        let output = Command::new(env!("CARGO_BIN_EXE_gitoodo"))
            .args(["pi-run", "--", "sh", "-c", script, reason])
            .output()
            .await
            .unwrap();
        assert_eq!(output.status.success(), success, "{reason}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        // A failed turn's status carries its text (`state=error:app=gitoodo:msg=…`).
        let expected_osc = if success {
            "\x1b]7501;state=done\x1b\\"
        } else {
            "\x1b]7501;state=error"
        };
        assert!(
            stdout.contains(expected_osc),
            "{reason}: missing {expected_osc:?} in {stdout:?}"
        );
    }
}

#[tokio::test]
async fn exit_zero_without_a_valid_agent_end_fails() {
    for (name, script) in [
        ("empty stream", "true"),
        ("bare agent_end", r#"echo '{"type":"agent_end"}'"#),
        (
            "aborted followed by toolResult",
            r#"echo '{"type":"agent_end","messages":[{"role":"assistant","stopReason":"aborted"},{"role":"toolResult"}]}'"#,
        ),
        (
            "turn without agent_end",
            r#"echo '{"type":"turn_start"}'; echo '{"type":"tool_execution_start","toolName":"read"}'"#,
        ),
        (
            "truncated agent_end",
            r#"printf '{"type":"agent_end","messages":[{"role":"assistant","stopReason":"err'"#,
        ),
        (
            "truncated agent_end after earlier stop",
            r#"echo '{"type":"agent_end","messages":[{"role":"assistant","stopReason":"stop"}]}'
               printf '{"type":"agent_end","messages":[{"role":"assistant","stopReason":"err'"#,
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_gitoodo"))
            .args(["pi-run", "--", "sh", "-c", script])
            .output()
            .await
            .unwrap();
        assert!(
            !output.status.success(),
            "{name} must not succeed when Pi exits 0 without a valid agent_end"
        );
    }
}

#[tokio::test]
async fn terminal_input_forwards_escape_and_follow_up_to_pi() {
    use tokio::io::AsyncWriteExt as _;

    let dir = tempfile::tempdir().unwrap();
    let script = r#"
        read -r initial || exit 2
        echo "$initial" > seen.log
        echo '{"type":"turn_start"}'
        read -r abort_cmd || exit 3
        echo "$abort_cmd" >> seen.log
        echo '{"type":"agent_end","messages":[{"role":"assistant","stopReason":"aborted"}]}'
        echo '{"type":"agent_settled","aborted":true}'
        read -r followup_cmd || exit 4
        echo "$followup_cmd" >> seen.log
        echo '{"type":"turn_start"}'
        echo '{"type":"agent_end","messages":[{"role":"assistant","stopReason":"stop"}]}'
        echo '{"type":"agent_settled","aborted":false}'
        exit 0
    "#;
    let mut worker = Command::new(env!("CARGO_BIN_EXE_gitoodo"))
        .args([
            "pi-run",
            "--",
            "sh",
            "-c",
            script,
            "stub",
            "--",
            "initial task",
        ])
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = worker.stdin.take().unwrap();
    let mut lines = BufReader::new(worker.stdout.take().unwrap()).lines();
    tokio::time::timeout(Duration::from_secs(10), async {
        // Wait until Pi started the first turn.
        loop {
            let line = lines.next_line().await.unwrap().unwrap();
            if line.contains("Calling the model") {
                break;
            }
        }
        stdin.write_all(b"\x1b").await.unwrap();
        stdin.flush().await.unwrap();
        loop {
            let line = lines.next_line().await.unwrap().unwrap();
            if line.contains("Interrupted") {
                break;
            }
        }
        stdin.write_all(b"follow up message\n").await.unwrap();
        stdin.flush().await.unwrap();
        assert!(worker.wait().await.unwrap().success());
    })
    .await
    .unwrap();
    let log = std::fs::read_to_string(dir.path().join("seen.log")).unwrap();
    assert!(
        log.contains("\"type\":\"prompt\"") && log.contains("initial task"),
        "{log}"
    );
    assert!(log.contains("\"type\":\"abort\""), "{log}");
    assert!(log.contains("follow up message"), "{log}");
}
