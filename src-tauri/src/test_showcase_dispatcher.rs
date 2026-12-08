//! A simulated dispatcher for the showcase of the test access build (#915): the session tiles get
//! a live terminal, and steering (hold, resume, instruct, cancel, stop, restart, park) changes
//! what the dispatcher lists, so a check of the real app can exercise every control without a
//! worker behind it. The terminal speaks the real attach protocol over an in-memory stream, so
//! the app's own client and terminal code run unchanged. `GITOODO_TEST_SHOWCASE_SESSIONS=N`
//! (see [`crate::test_showcase::extra_sessions`]) fills the grid with more running sessions.
//! Compiled only with the `test-access` feature.

use gitoodo_core::dispatcher_rpc::{Frame, Request, encode_hex};
use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tokio::io::BufReader;
use tokio::sync::broadcast;

/// What steering did to one session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Steered {
    /// Soft pause (`Hold`), until `Resume`.
    pub held: bool,
    /// Ended by `Cancel`, `Stop` or `Park`: the dispatcher no longer lists it.
    pub gone: bool,
    /// `Restart`s on top of the showcase's own count.
    pub restarts: u32,
}

struct Sim {
    steered: Mutex<HashMap<String, Steered>>,
    /// Terminal lines for the open views: `(issue, bytes)`.
    lines: broadcast::Sender<(String, Vec<u8>)>,
}

fn sim() -> &'static Sim {
    static SIM: OnceLock<Sim> = OnceLock::new();
    SIM.get_or_init(|| Sim {
        steered: Mutex::new(HashMap::new()),
        lines: broadcast::channel(64).0,
    })
}

/// Steering so far for `issue` (`account/owner/name#n`).
pub fn steered(issue: &str) -> Steered {
    sim()
        .steered
        .lock()
        .map(|map| map.get(issue).copied().unwrap_or_default())
        .unwrap_or_default()
}

fn say(issue: &str, text: &str) {
    let _ = sim()
        .lines
        .send((issue.to_owned(), format!("\r\n{text}\r\n").into_bytes()));
}

/// Applies a steering request the way the dispatcher would and echoes it into the terminal.
///
/// # Errors
/// The dispatcher's refusal: the session already ended.
pub fn steer(request: &Request) -> Result<(), String> {
    let (issue, note): (&str, String) = match request {
        Request::Hold { issue } => (
            issue,
            "⏸  Paused: finishing this step, then waiting.".into(),
        ),
        Request::Resume { issue } => (issue, "▶  Resumed: carrying on.".into()),
        Request::Instruct { issue, text } => (issue, format!("› {text}")),
        Request::Cancel { issue } => (
            issue,
            "■  Cancelled: the issue goes back to the queue.".into(),
        ),
        Request::Stop { issue } => (issue, "■  Stopped: the issue waits for a human.".into()),
        Request::Park { issue } => (issue, "■  Parked: waiting for an answer.".into()),
        Request::Restart { issue } => (issue, "↻  Restarted in the same worktree.".into()),
        _ => return Ok(()),
    };
    {
        let mut map = sim().steered.lock().map_err(|e| e.to_string())?;
        let entry = map.entry(issue.to_owned()).or_default();
        if entry.gone {
            return Err(format!("no running worker for {issue}"));
        }
        match request {
            Request::Hold { .. } => entry.held = true,
            Request::Resume { .. } => entry.held = false,
            Request::Cancel { .. } | Request::Stop { .. } | Request::Park { .. } => {
                entry.gone = true;
            }
            Request::Restart { .. } => {
                entry.held = false;
                entry.restarts += 1;
            }
            _ => {}
        }
    }
    say(issue, &note);
    Ok(())
}

/// `owner/repo#n` of the session key `account/owner/repo#n`: an agent never sees the account.
fn shown_issue(key: &str) -> &str {
    match key.split_once('/') {
        Some((_, rest)) if rest.contains('/') => rest,
        _ => key,
    }
}

/// The first screen of a session: what an agent shows while it works on `title`.
fn backlog(issue: &str, title: &str) -> String {
    let issue = shown_issue(issue);
    let lines = [
        format!("\x1b[1m● Working on {issue}\x1b[0m"),
        format!("  {title}"),
        String::new(),
        "\x1b[2m⎿  Read the issue and the linked discussion\x1b[0m".to_owned(),
        "\x1b[2m⎿  Searched the code for the affected module\x1b[0m".to_owned(),
        "\x1b[32m✔\x1b[0m Plan: change the module, add tests, update the changelog".to_owned(),
        "\x1b[33m…\x1b[0m Running the tests".to_owned(),
        String::new(),
        "> ".to_owned(),
    ];
    lines.join("\r\n")
}

/// Serves one attach on `stream` like the dispatcher: the backlog and size first, then echoed
/// keystrokes, steering notes and a heartbeat line every few seconds while not held.
pub async fn serve<S>(stream: S, title: String)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let Ok(Some(Request::Attach { issue, .. })) =
        read_message::<Request, _>(&mut reader, MAX_REPLY).await
    else {
        return;
    };
    let output = |bytes: &[u8]| Frame::Output {
        hex: encode_hex(bytes),
    };
    let (mut cols, mut rows) = (100_u16, 30_u16);
    // As the dispatcher: the size first, then the screen drawn for it.
    if write_message(&mut write, &Frame::Size { cols, rows })
        .await
        .is_err()
        || write_message(&mut write, &output(backlog(&issue, &title).as_bytes()))
            .await
            .is_err()
    {
        return;
    }
    let mut lines = sim().lines.subscribe();
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(4));
    tick.tick().await;
    let mut step = 0_u32;
    loop {
        let frame = tokio::select! {
            frame = read_message::<Frame, _>(&mut reader, MAX_REPLY) => frame,
            line = lines.recv() => {
                if let Ok((target, bytes)) = line {
                    if target == issue && write_message(&mut write, &output(&bytes)).await.is_err() {
                        return;
                    }
                }
                continue;
            }
            _ = tick.tick() => {
                let now = steered(&issue);
                if now.gone {
                    let _ = write_message(&mut write, &Frame::Exit { code: Some(0) }).await;
                    return;
                }
                if !now.held {
                    step += 1;
                    let text = format!("\r\n\x1b[2m⎿  Step {step}: tests pass, next change\x1b[0m\r\n> ");
                    if write_message(&mut write, &output(text.as_bytes())).await.is_err() {
                        return;
                    }
                }
                continue;
            }
        };
        match frame {
            Ok(Some(Frame::Input { hex })) => {
                let Some(bytes) = gitoodo_core::dispatcher_rpc::decode_hex(&hex) else {
                    continue;
                };
                // A terminal echo: Enter starts a new prompt line.
                let echo: Vec<u8> = bytes
                    .iter()
                    .flat_map(|b| {
                        if *b == b'\r' {
                            b"\r\n> ".to_vec()
                        } else {
                            vec![*b]
                        }
                    })
                    .collect();
                if write_message(&mut write, &output(&echo)).await.is_err() {
                    return;
                }
            }
            Ok(Some(Frame::Resize { cols: c, rows: r })) if (c, r) != (cols, rows) => {
                (cols, rows) = (c, r);
                if write_message(&mut write, &Frame::Size { cols, rows })
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Ok(Some(_)) => {}
            // The view detached.
            Ok(None) | Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steering_changes_what_the_dispatcher_lists() {
        let issue = "acc/o/n#915";
        let req = |r: fn(String) -> Request| r(issue.to_owned());
        steer(&req(|issue| Request::Hold { issue })).unwrap();
        assert!(steered(issue).held);
        steer(&req(|issue| Request::Resume { issue })).unwrap();
        assert!(!steered(issue).held);
        steer(&req(|issue| Request::Restart { issue })).unwrap();
        assert_eq!(steered(issue).restarts, 1);
        steer(&req(|issue| Request::Cancel { issue })).unwrap();
        assert!(steered(issue).gone);
        // An ended session refuses further steering, as the dispatcher does.
        assert!(steer(&req(|issue| Request::Hold { issue })).is_err());
    }

    #[tokio::test]
    async fn the_app_client_attaches_types_and_sees_the_echo() {
        use gitoodo_core::dispatcher_client::{Event, attach_over};
        let (client, server) = tokio::io::duplex(1 << 16);
        tokio::spawn(serve(server, "Title".into()));
        let (input, mut events) = attach_over(client, "acc/o/n#916", true, false)
            .await
            .unwrap();
        // As the dispatcher: the size first, then the screen drawn for it.
        assert_eq!(events.recv().await, Some(Event::Size(100, 30)));
        let Some(Event::Output(first)) = events.recv().await else {
            panic!("no backlog");
        };
        let first = String::from_utf8_lossy(&first);
        assert!(first.contains("Working on o/n#916"));
        assert!(!first.contains("acc/"));
        assert!(input.send_input(b"hi"));
        assert_eq!(events.recv().await, Some(Event::Output(b"hi".to_vec())));
        steer(&Request::Instruct {
            issue: "acc/o/n#916".into(),
            text: "check the map".into(),
        })
        .unwrap();
        let Some(Event::Output(note)) = events.recv().await else {
            panic!("no instruction");
        };
        assert!(String::from_utf8_lossy(&note).contains("› check the map"));
    }
}
