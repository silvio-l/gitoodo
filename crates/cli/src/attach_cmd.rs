//! `gitoodo attach [--host <name>] <issue>`: the terminal of a worker from anywhere. Local workers
//! over the dispatcher socket, remote ones over the SSH bridge to the satellite service. Raw mode,
//! detach with Ctrl-] ; the worker keeps running.

use gitoodo_core::dispatcher_rpc::{Frame, Reply, Request, decode_hex, encode_hex};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};
use std::io::Write as _;
use std::process::ExitCode;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, BufReader};

/// Detach key: Ctrl-] (0x1d), as in telnet.
pub const DETACH: u8 = 0x1d;

#[derive(Debug, PartialEq, Eq)]
pub struct AttachArgs {
    pub host: Option<String>,
    pub issue: String,
}

/// Parses `[--host <name>] <issue>`.
///
/// # Errors
/// Missing issue, unknown option.
pub fn parse(flags: &[&str]) -> Result<AttachArgs, String> {
    let (mut host, mut issue) = (None, None);
    let mut i = 0;
    while i < flags.len() {
        match flags[i] {
            "--host" => {
                host = Some(
                    flags
                        .get(i + 1)
                        .ok_or("missing value for --host")?
                        .to_string(),
                );
                i += 2;
            }
            o if o.starts_with("--") => return Err(format!("unknown option {o}")),
            word => {
                if issue.replace(word.to_owned()).is_some() {
                    return Err("only one worker".into());
                }
                i += 1;
            }
        }
    }
    Ok(AttachArgs {
        host,
        issue: issue.ok_or("usage: gitoodo attach [--host <name>] <issue>")?,
    })
}

/// Splits keystrokes at the detach key: bytes to forward, and whether to detach.
#[must_use]
pub fn filter_input(bytes: &[u8]) -> (&[u8], bool) {
    bytes
        .iter()
        .position(|b| *b == DETACH)
        .map_or((bytes, false), |at| (&bytes[..at], true))
}

pub async fn run(args: AttachArgs) -> ExitCode {
    match run_inner(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            crate::err(&format!("gitoodo attach: {message}"));
            ExitCode::FAILURE
        }
    }
}

async fn run_inner(args: AttachArgs) -> Result<(), String> {
    // The terminal command types into the worker by design.
    let request = Request::Attach {
        issue: args.issue.clone(),
        interactive: true,
        sizing: false,
    };
    match args.host {
        None => {
            let socket = gitoodo_core::dispatcher_rpc::socket_path()?;
            let stream = gitoodo_core::dispatcher_client::connect(&socket)
                .await
                .map_err(|e| format!("dispatcher not reachable: {e}"))?;
            let (r, w) = tokio::io::split(stream);
            stream_terminal(r, w, &request).await
        }
        Some(name) => {
            let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
            let config = Config::load(&dir)?;
            let host = config
                .hosts
                .iter()
                .find(|h| h.name == name)
                .ok_or_else(|| format!("unknown host {name} (gitoodo host list)"))?;
            let (session, _) = gitoodo_core::satellite_client::hello(&host.link()).await?;
            drop(session);
            let session = gitoodo_core::satellite_client::Session::open(&host.link()).await?;
            let (r, w) = session.split();
            stream_terminal(r, w, &request).await
        }
    }
}

fn stty(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("stty")
        .args(args)
        .stdin(std::process::Stdio::inherit())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn size() -> Option<(u16, u16)> {
    let text = stty(&["size"])?;
    let (rows, cols) = text.split_once(' ')?;
    Some((cols.parse().ok()?, rows.parse().ok()?))
}

struct RawMode(Option<String>);

impl RawMode {
    fn enter() -> Self {
        let saved = stty(&["-g"]);
        if saved.is_some() {
            let _ = stty(&["raw", "-echo"]);
        }
        Self(saved)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        if let Some(saved) = &self.0 {
            let _ = stty(&[saved]);
        }
    }
}

async fn stream_terminal<R, W>(read: R, mut write: W, request: &Request) -> Result<(), String>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    write_message(&mut write, request)
        .await
        .map_err(|e| e.to_string())?;
    if let Some((cols, rows)) = size() {
        write_message(&mut write, &Frame::Resize { cols, rows })
            .await
            .map_err(|e| e.to_string())?;
    }
    let mut reader = BufReader::new(read);
    // A refusal arrives as one Reply line instead of frames.
    let raw = RawMode::enter();
    let mut stdin = tokio::io::stdin();
    let mut buf = [0u8; 1024];
    let mut stdout = std::io::stdout();
    loop {
        tokio::select! {
            line = read_message::<serde_json::Value, _>(&mut reader, MAX_REPLY) => {
                let Some(value) = line.map_err(|e| e.to_string())? else {
                    return Err("connection closed".into());
                };
                if let Ok(Reply::Error { message }) = serde_json::from_value::<Reply>(value.clone()) {
                    return Err(message);
                }
                match serde_json::from_value::<Frame>(value) {
                    Ok(Frame::Output { hex }) => {
                        if let Some(bytes) = decode_hex(&hex) {
                            let _ = stdout.write_all(&bytes);
                            let _ = stdout.flush();
                        }
                    }
                    Ok(Frame::Exit { code }) => {
                        drop(raw);
                        crate::out(&format!("\nworker ended (exit {code:?})"));
                        return Ok(());
                    }
                    _ => {}
                }
            }
            n = stdin.read(&mut buf) => {
                let n = n.map_err(|e| e.to_string())?;
                if n == 0 {
                    return Ok(());
                }
                let (keys, detach) = filter_input(&buf[..n]);
                if !keys.is_empty() {
                    write_message(&mut write, &Frame::Input { hex: encode_hex(keys) })
                        .await
                        .map_err(|e| e.to_string())?;
                }
                if detach {
                    drop(raw);
                    crate::out("\ndetached; the worker keeps running");
                    return Ok(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_detach_table() {
        assert_eq!(
            parse(&["a/o/r#1"]),
            Ok(AttachArgs {
                host: None,
                issue: "a/o/r#1".into()
            })
        );
        assert_eq!(
            parse(&["--host", "box", "a/o/r#1"]).map(|a| a.host),
            Ok(Some("box".into()))
        );
        assert!(parse(&[]).is_err());
        assert!(parse(&["--bogus", "x"]).is_err());
        assert_eq!(filter_input(b"ab"), (&b"ab"[..], false));
        assert_eq!(filter_input(b"ab\x1dcd"), (&b"ab"[..], true));
    }
}
