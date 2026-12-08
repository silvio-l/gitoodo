//! Whether the system reports an active assistive technology (#1385). The session terminal turns
//! on its screen reader mode then, so its lines reach the accessibility tree. Clients the system
//! does not announce (for example a generic accessibility client on macOS) are covered by the
//! `terminal_screen_reader` setting instead.

/// True while a screen reader or comparable assistive technology runs: VoiceOver or Switch
/// Control on macOS, the system's screen-reader flag on Windows; always false elsewhere.
#[tauri::command]
pub fn assistive_tech_active() -> bool {
    detect()
}

#[cfg(target_os = "macos")]
fn detect() -> bool {
    use objc2_app_kit::NSWorkspace;
    let workspace = NSWorkspace::sharedWorkspace();
    workspace.isVoiceOverEnabled() || workspace.isSwitchControlEnabled()
}

#[cfg(windows)]
fn detect() -> bool {
    gitoodo_pipe_security::screen_reader_active()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn detect() -> bool {
    false
}
