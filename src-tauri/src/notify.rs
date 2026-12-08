//! System notifications. macOS posts through `UNUserNotificationCenter` once the user allowed it
//! with a click (`notify_macos`, #1215); MSIX uses its package identity (`notify_windows`), while
//! direct Windows builds and Linux use the Tauri notification plugin. A failed
//! send is logged without its text. Background in `docs/permissions.md`, "Notifications".

#![cfg_attr(
    not(any(target_os = "macos", test)),
    expect(dead_code, reason = "the permission flow only runs on macOS")
)]

use crate::notify_target::NotifyTarget;
use serde::Serialize;
use tauri::{AppHandle, Runtime};

/// What the system allows for Gitoodo's notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Granted,
    Denied,
    /// Not asked yet (macOS): the system shows its prompt on the first request, which only the
    /// user's click on "Allow notifications" makes (#1215). Until then nothing is posted.
    Undecided,
    /// The platform cannot report it (Windows, Linux, unbundled dev builds), or the request failed.
    Unknown,
}

impl Permission {
    /// Result of an authorization request: `granted` as the system answered, `failed` when it
    /// also reported an error (then a "no" is not a decision of the user).
    #[must_use]
    pub const fn from_request(granted: bool, failed: bool) -> Self {
        match (granted, failed) {
            (true, _) => Self::Granted,
            (false, false) => Self::Denied,
            (false, true) => Self::Unknown,
        }
    }
}

/// Shows one system notification; failures are logged, never raised. A click opens `target` in
/// the app where the platform reports clicks (`notify_target`).
pub fn show<R: Runtime>(
    app: &AppHandle<R>,
    title: String,
    body: String,
    target: Option<NotifyTarget>,
) {
    #[cfg(feature = "test-access")]
    {
        let _ = app;
        let target = target.as_ref().map(NotifyTarget::encode);
        crate::test_access::record_notification(&title, &body, target.as_deref());
    }
    #[cfg(not(feature = "test-access"))]
    show_system(app, title, body, target);
}

#[cfg(not(feature = "test-access"))]
fn show_system<R: Runtime>(
    app: &AppHandle<R>,
    title: String,
    body: String,
    target: Option<NotifyTarget>,
) {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        crate::notify_macos::show(title, body, target);
    }
    // MSIX (the store build, or the direct build installed from the MSIX): the package identity's
    // own notifier; the plugin's fixed identifier is not the package's AUMID. Its toast reports
    // the click with the launch arguments.
    #[cfg(windows)]
    if cfg!(feature = "store") || crate::packaged::is_packaged() {
        let launch = target.as_ref().map(NotifyTarget::encode);
        let handle = app.clone();
        let on_click = move |arguments: String| {
            crate::notify_target::clicked(&handle, NotifyTarget::decode(&arguments));
        };
        if let Err(err) = crate::notify_windows::show(&title, &body, launch.as_deref(), on_click) {
            tracing::warn!(event = "notification_error", error = %err.code(), "sending a packaged notification failed");
        }
        return;
    }
    // The plugin reports no click on the desktop: a click only brings the app forward.
    #[cfg(not(target_os = "macos"))]
    {
        use tauri_plugin_notification::NotificationExt as _;
        let _ = target;
        if let Err(err) = app.notification().builder().title(title).body(body).show() {
            tracing::warn!(
                event = "notification_error",
                component = "notify",
                error = %err,
                "sending a system notification failed"
            );
        }
    }
}

/// Lets a click on a notification open its target (#939). macOS only: the notification center
/// reports the click to a delegate; elsewhere the toast itself reports it (`notify_windows`) or
/// nothing does (notification plugin).
pub fn handle_clicks<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(all(target_os = "macos", not(feature = "test-access")))]
    crate::notify_macos::handle_clicks(app);
    #[cfg(not(all(target_os = "macos", not(feature = "test-access"))))]
    let _ = app;
}

/// Longest title or body a view may post; the rest is cut.
const ATTENTION_MAX: usize = 300;

/// A system notification for something only the user can fix (#885), posted by the view that
/// noticed it (an expired sign-in, a keychain approval). Texts come in the UI language; they are
/// cut to one short line each and never carry a token (the view only knows problem kinds). A
/// click opens `target` when the view names one (the disk warning opens Storage, #970).
#[tauri::command]
pub fn notify_attention<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    body: String,
    target: Option<NotifyTarget>,
) {
    show(&app, one_line(&title), one_line(&body), target);
}

fn one_line(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(ATTENTION_MAX)
        .collect()
}

/// The current notification permission without asking (#1215): no system prompt, an undecided
/// state reads as `Unknown`. For pages that only show the state.
#[tauri::command]
pub async fn notification_status() -> Permission {
    if cfg!(feature = "test-access") {
        return Permission::Granted;
    }
    #[cfg(target_os = "macos")]
    {
        crate::notify_macos::status().await
    }
    #[cfg(not(target_os = "macos"))]
    {
        Permission::Unknown
    }
}

/// Asks for the permission where the user clicked for it (the "Allow notifications" button of the
/// onboarding and of the notifications page). The app never asks by itself, not at start and not
/// before a post (#1215).
#[tauri::command]
pub async fn notification_permission() -> Permission {
    // Test build: no system prompt nobody could answer.
    if cfg!(feature = "test-access") {
        return Permission::Granted;
    }
    #[cfg(target_os = "macos")]
    {
        crate::notify_macos::permission().await
    }
    #[cfg(not(target_os = "macos"))]
    {
        Permission::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attention_texts_are_one_capped_line() {
        assert_eq!(
            one_line("  Sign-in\n expired\tfor  acme "),
            "Sign-in expired for acme"
        );
        assert_eq!(one_line(&"x".repeat(1000)).chars().count(), ATTENTION_MAX);
    }

    #[test]
    fn request_answer_maps_to_permission() {
        assert_eq!(Permission::from_request(true, false), Permission::Granted);
        assert_eq!(Permission::from_request(true, true), Permission::Granted);
        assert_eq!(Permission::from_request(false, false), Permission::Denied);
        assert_eq!(Permission::from_request(false, true), Permission::Unknown);
    }

    #[test]
    fn permission_serializes_for_the_frontend() {
        let json = serde_json::to_string(&[
            Permission::Granted,
            Permission::Denied,
            Permission::Undecided,
            Permission::Unknown,
        ])
        .unwrap();
        assert_eq!(json, r#"["granted","denied","undecided","unknown"]"#);
    }
}
