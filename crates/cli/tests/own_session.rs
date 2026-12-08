//! The user's own session (#991) under a real `gitoodo worker-host`, started the way the app
//! starts it (`worker_host_client::launch`) and attached the way the app's terminal attaches
//! (`dispatcher_client::attach_host`): the agent sees no credentials, takes typing and ends with
//! its code; a session the person closes ends at once.
//!
//! Everything runs in temporary folders; nothing here touches an installed Gitoodo.

#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::agent::AgentKind;
use gitoodo_core::dispatcher_client::{Event, attach_host};
use gitoodo_core::orchestration::dispatch::handover::{self, HostSpec};
use gitoodo_core::own_session;
use gitoodo_core::worker_host_client::{info, kill, launch};
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

fn spec(dir: &Path, script: &str) -> HostSpec {
    let id = handover::new_host_id().unwrap();
    let vars = [("KEEP_ME", "yes"), ("GITHUB_TOKEN", "secret-value")]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
    HostSpec {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        cwd: dir.to_path_buf(),
        env: own_session::session_env(vars, None),
        clean_env: true,
        agent: None,
        transcript: None,
        socket: handover::host_socket(dir, &id),
        runs_dir: dir.to_path_buf(),
        host_id: id,
        orphan_secs: own_session::NEVER_ORPHAN,
        supervisor_pid: None,
    }
}

async fn output_until(events: &mut tokio::sync::mpsc::Receiver<Event>, needle: &str) -> String {
    let mut text = String::new();
    while !text.contains(needle) {
        match tokio::time::timeout(Duration::from_secs(20), events.recv()).await {
            Ok(Some(Event::Output(bytes))) => text.push_str(&String::from_utf8_lossy(&bytes)),
            Ok(Some(Event::Size(..))) => {}
            other => panic!("no {needle:?} in {text:?}: {other:?}"),
        }
    }
    text
}

#[tokio::test(flavor = "multi_thread")]
async fn an_own_session_runs_without_credentials_takes_typing_and_ends() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(
        dir.path(),
        "echo keep=$KEEP_ME token=[$GITHUB_TOKEN]; read line; echo got:$line; exit 4",
    );
    let socket = spec.socket.clone();
    let exe = Path::new(env!("CARGO_BIN_EXE_gitoodo")).to_path_buf();
    let launched = tokio::task::spawn_blocking(move || launch(&exe, &spec))
        .await
        .unwrap();
    assert!(launched.is_ok(), "{launched:?}");

    let (input, mut events) = attach_host(&socket).await.unwrap();
    let text = output_until(&mut events, "]").await;
    assert!(text.contains("keep=yes token=[]"), "{text}");
    assert!(!text.contains("secret-value"));

    assert!(input.send_input(b"ping\r"));
    output_until(&mut events, "got:ping").await;
    let last = loop {
        match tokio::time::timeout(Duration::from_secs(20), events.recv()).await {
            Ok(Some(Event::Output(_) | Event::Size(..))) => {}
            other => break other,
        }
    };
    assert_eq!(last, Ok(Some(Event::Exit(Some(4)))));
    drop(input);
}

#[tokio::test(flavor = "multi_thread")]
async fn clipboard_image_reaches_each_own_session() {
    image_reaches_each_own_session(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dropped_image_reaches_each_own_session() {
    image_reaches_each_own_session(true).await;
}

async fn image_reaches_each_own_session(dropped: bool) {
    use std::os::unix::fs::PermissionsExt as _;

    let exe = Path::new(env!("CARGO_BIN_EXE_gitoodo"));
    for kind in [AgentKind::Codex, AgentKind::ClaudeCode, AgentKind::Gemini] {
        let dir = tempfile::tempdir().unwrap();
        let agent = dir.path().join("terminal-fixture");
        std::fs::write(&agent, "#!/bin/sh\nstty -echo -icanon\nprintf '\\033[?2004h%s\\n%s\\nready\\n' \"$1\" \"$2\"\nexec cat -v").unwrap();
        std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut spec = spec(dir.path(), "");
        spec.program = agent.to_string_lossy().into_owned();
        spec.args.clear();
        spec.agent = Some(kind);
        let socket = spec.socket.clone();
        launch(exe, &spec).unwrap();
        let (input, mut events) = attach_host(&socket).await.unwrap();
        let startup = output_until(&mut events, "ready").await;

        if dropped {
            let source = dir.path().join("my screenshot.PNG");
            std::fs::write(&source, b"test image").unwrap();
            assert!(input.send_paths(vec![source.to_string_lossy().into_owned()]));
        } else {
            assert!(input.send_file("screenshot.png", b"test image"));
        }
        assert!(input.send_input(b"end-of-input\r"));
        let text = output_until(&mut events, "end-of-input").await;
        let (before, path) = text.rsplit_once("^[[200~").unwrap();
        let (path, _) = path.split_once("^[[201~").unwrap();
        let kept = std::fs::read(path);
        let _ = std::fs::remove_file(path);
        kill(socket).await;
        assert!(path.contains("/paste-"), "{kind:?}: {text:?}");
        assert_eq!(
            before.ends_with(" @"),
            kind == AgentKind::Gemini,
            "{kind:?} must receive its image reference: {text:?}"
        );
        if kind == AgentKind::Gemini {
            let dir = Path::new(path).parent().unwrap().to_str().unwrap();
            assert!(
                startup.contains(&format!("--include-directories\r\n{dir}\r\n")),
                "{startup:?}"
            );
        } else {
            assert!(!startup.contains("--include-directories"), "{startup:?}");
        }
        assert_eq!(kept.unwrap(), b"test image");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn gemini_worker_sends_clipboard_image_as_an_acp_content_block() {
    gemini_worker_sends_image_as_an_acp_content_block(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn gemini_worker_sends_dropped_image_as_an_acp_content_block() {
    gemini_worker_sends_image_as_an_acp_content_block(true).await;
}

async fn gemini_worker_sends_image_as_an_acp_content_block(dropped: bool) {
    use gitoodo_core::agent::worker::ACP_TERMINAL;
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("gemini-fixture");
    // Keep the initial turn open until the viewer sends its follow-up through the PTY.
    std::fs::write(
        &agent,
        r#"#!/bin/sh
while IFS= read -r message; do
    id=$(printf '%s' "$message" | sed 's/.*"id":\([0-9][0-9]*\).*/\1/')
    case "$message" in
        *'"method":"initialize"'*)
            printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentCapabilities":{"promptCapabilities":{"image":true}}}}\n' "$id" ;;
        *'"method":"session/new"'*)
            printf '{"jsonrpc":"2.0","id":%s,"result":{"sessionId":"fixture"}}\n' "$id" ;;
        *'"method":"session/prompt"'*)
            if [ -z "$initial" ]; then
                initial=$id
                text=fixture-ready
            else
                case "$message" in
                    *'"data":"dGVzdCBpbWFnZQ=="'*'"mimeType":"image/png"'*'"type":"image"'*'"text":"Describe this"'*) text=fixture-image ;;
                    *) text=fixture-text-only ;;
                esac
            fi
            printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fixture","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"%s"}}}}\n' "$text"
            if [ "$text" != fixture-ready ]; then
                printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id"
            fi ;;
        *'"method":"session/cancel"'*)
            printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"cancelled"}}\n' "$initial" ;;
    esac
done
"#,
    )
    .unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut launch_spec = spec(dir.path(), "");
    launch_spec.program = agent.to_string_lossy().into_owned();
    launch_spec.args = [ACP_TERMINAL, "--experimental-acp", "Start"]
        .map(str::to_owned)
        .to_vec();
    let socket = launch_spec.socket.clone();
    let exe = Path::new(env!("CARGO_BIN_EXE_gitoodo"));
    launch(exe, &launch_spec).unwrap();
    let (input, mut events) = attach_host(&socket).await.unwrap();
    output_until(&mut events, "fixture-ready").await;
    assert!(input.send_input(b"/interrupt\r"));
    output_until(&mut events, "Enter a message to continue.").await;
    assert!(input.send_input(b"Describe this"));
    if dropped {
        let source = dir.path().join("my screenshot.PNG");
        std::fs::write(&source, b"test image").unwrap();
        assert!(input.send_paths(vec![source.to_string_lossy().into_owned()]));
    } else {
        assert!(input.send_file("screenshot.png", b"test image"));
    }
    assert!(input.send_input(b"\r"));
    let outcome = output_until(&mut events, "fixture-").await;
    kill(socket).await;
    assert!(outcome.contains("fixture-image"), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_an_own_session_ends_its_agent() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(dir.path(), "echo up; sleep 60");
    let socket = spec.socket.clone();
    let exe = Path::new(env!("CARGO_BIN_EXE_gitoodo")).to_path_buf();
    tokio::task::spawn_blocking(move || launch(&exe, &spec))
        .await
        .unwrap()
        .unwrap();
    // Nobody is attached, yet the session keeps running: only the person ends it.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!info(&socket).await.unwrap().exited);

    kill(socket.clone()).await;
    let mut gone = false;
    for _ in 0..100 {
        if info(&socket).await.is_none() {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(gone, "the host must end with its closed session");
}

/// A host of a program signed ad-hoc (every `cargo build`) is no launchd job of its own: macOS
/// would ask about every protected folder it touches for that one build, and keep no answer.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_of_an_ad_hoc_build_runs_as_a_child_of_its_starter() {
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(dir.path(), "echo up; sleep 60");
    let socket = spec.socket.clone();
    let exe = Path::new(env!("CARGO_BIN_EXE_gitoodo")).to_path_buf();
    let (pid, _) = tokio::task::spawn_blocking(move || launch(&exe, &spec))
        .await
        .unwrap()
        .unwrap();
    let parent = std::process::Command::new("/bin/ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    kill(socket).await;
    let parent = String::from_utf8_lossy(&parent.stdout).trim().to_owned();
    assert_eq!(parent, std::process::id().to_string());
}
