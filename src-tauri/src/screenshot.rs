//! Taking a screenshot from within the app (#1857): the new-task and feedback dialogs offer
//! "Take screenshot", which hands the choice of area or window to the system's own capture tool
//! and returns the picture to the dialog, which opens it in the annotation editor right away.
//!
//! macOS has `/usr/sbin/screencapture` on every Mac: `-i` lets the person drag an area or press
//! Space to pick a window, Escape cancels. Gitoodo's window steps aside while the person picks, so
//! the picture shows what is behind it. Elsewhere the dialogs keep the paste path (the system
//! shortcut, then Cmd/Ctrl+V) and offer no button. The picture is never logged and its temporary
//! file is removed before the command returns.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use tauri::Manager as _;

/// A capture larger than this is not read (a full 6K screen as PNG stays well below).
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "only the macOS code and the tests use it")
)]
const MAX_CAPTURE_BYTES: u64 = 64 * 1024 * 1024;

/// What a capture brought back.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "Ok and Cancelled come from the macOS capture")
)]
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Capture {
    /// A PNG as standard Base64.
    Ok { data: String },
    /// The person pressed Escape or clicked away.
    Cancelled,
    /// The capture tool failed or left a file Gitoodo cannot use.
    Failed,
    /// This system has no capture tool Gitoodo can start.
    Unsupported,
}

/// Whether this system offers "Take screenshot".
#[must_use]
pub const fn supported() -> bool {
    cfg!(target_os = "macos")
}

/// The capture tool's arguments: interactive, silent, windows without their shadow, PNG.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "only the macOS code and the tests use it")
)]
fn capture_args(out: &std::path::Path) -> Vec<std::ffi::OsString> {
    ["-i", "-x", "-o", "-t", "png"]
        .iter()
        .map(std::ffi::OsString::from)
        .chain(std::iter::once(out.as_os_str().to_owned()))
        .collect()
}

/// The result for what the capture tool left in `out`: nothing (cancelled), a PNG or junk.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "only the macOS code and the tests use it")
)]
fn read_capture(out: &std::path::Path) -> Capture {
    let Ok(meta) = std::fs::metadata(out) else {
        return Capture::Cancelled;
    };
    if meta.len() == 0 {
        return Capture::Cancelled;
    }
    if meta.len() > MAX_CAPTURE_BYTES {
        return Capture::Failed;
    }
    match std::fs::read(out) {
        Ok(bytes) if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => Capture::Ok {
            data: STANDARD.encode(bytes),
        },
        _ => Capture::Failed,
    }
}

#[cfg(target_os = "macos")]
fn run_capture() -> Capture {
    let Ok(dir) = tempfile::Builder::new().prefix("gitoodo-shot").tempdir() else {
        return Capture::Failed;
    };
    let out = dir.path().join("shot.png");
    let status = std::process::Command::new("/usr/sbin/screencapture")
        .args(capture_args(&out))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    match status {
        // screencapture exits 0 on Escape as well, leaving no file.
        Ok(status) if status.success() => read_capture(&out),
        Ok(_) if !out.exists() => Capture::Cancelled,
        _ => Capture::Failed,
    }
}

#[cfg(not(target_os = "macos"))]
const fn run_capture() -> Capture {
    Capture::Unsupported
}

/// Whether the dialogs show "Take screenshot".
#[tauri::command]
pub const fn screenshot_supported() -> bool {
    supported()
}

/// Lets the person pick an area or a window and returns it as PNG. The calling window steps
/// aside while they pick and comes back to the front afterwards.
#[tauri::command]
pub async fn screenshot_capture(window: tauri::WebviewWindow) -> Capture {
    if !supported() {
        return Capture::Unsupported;
    }
    let hidden = window.is_visible().unwrap_or(false) && window.hide().is_ok();
    let result = tauri::async_runtime::spawn_blocking(run_capture)
        .await
        .unwrap_or(Capture::Failed);
    // The main window comes back the way the tray brings it (the popover at its icon).
    if window.label() == crate::tray::MAIN_WINDOW {
        crate::tray::show_main(window.app_handle());
    } else {
        if hidden {
            window.show().ok();
        }
        window.set_focus().ok();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Capture, capture_args, read_capture};

    #[test]
    fn no_file_means_the_person_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_capture(&dir.path().join("none.png")),
            Capture::Cancelled
        );
        let empty = dir.path().join("empty.png");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(read_capture(&empty), Capture::Cancelled);
    }

    #[test]
    fn only_a_png_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let junk = dir.path().join("junk.png");
        std::fs::write(&junk, b"GIF89a....").unwrap();
        assert_eq!(read_capture(&junk), Capture::Failed);
        let png = dir.path().join("shot.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
        assert_eq!(
            read_capture(&png),
            Capture::Ok {
                data: "iVBORw0KGgpyZXN0".to_owned()
            }
        );
    }

    #[test]
    fn the_tool_runs_interactive_and_silent() {
        let args = capture_args(std::path::Path::new("/tmp/x.png"));
        let args: Vec<_> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["-i", "-x", "-o", "-t", "png", "/tmp/x.png"]);
    }
}
