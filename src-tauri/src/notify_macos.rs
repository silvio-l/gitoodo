//! macOS notifications through `UNUserNotificationCenter`, the supported API since macOS 10.14.
//!
//! The center belongs to the app bundle: it is only touched when the process runs from an
//! `.app` (an unbundled dev binary would make it raise). Only a click on "Allow notifications"
//! requests authorization (#1215); a post reads the current decision without asking and is
//! skipped unless the user allowed it. Completion handlers run on a system queue; errors are
//! logged as a reason only (reading `NSError` itself would need `unsafe`).

use crate::notify::Permission;
use crate::notify_target::{NotifyTarget, target_of, with_target};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNNotificationSound, UNUserNotificationCenter,
};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Runtime};

/// Last answer of the system, for when a fresh one does not arrive in time.
static LAST: AtomicU8 = AtomicU8::new(UNKNOWN);
const UNKNOWN: u8 = 0;
const GRANTED: u8 = 1;
const DENIED: u8 = 2;
const UNDECIDED: u8 = 3;

/// Distinguishes notifications posted within the same millisecond.
static SEQ: AtomicU64 = AtomicU64::new(0);

/// How long the settings page waits for the system's answer (a pending prompt keeps it open).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

/// Whether `exe` is the executable inside an app bundle (`X.app/Contents/MacOS/x`).
#[must_use]
pub fn is_bundle_executable(exe: &Path) -> bool {
    let Some(macos) = exe.parent() else {
        return false;
    };
    let Some(contents) = macos.parent() else {
        return false;
    };
    macos.file_name().is_some_and(|n| n == "MacOS")
        && contents.file_name().is_some_and(|n| n == "Contents")
        && contents
            .parent()
            .and_then(Path::extension)
            .is_some_and(|ext| ext == "app")
}

/// Identifier of one notification request; unique so a new one never replaces an older one.
#[must_use]
pub fn request_identifier(millis: u128, seq: u64) -> String {
    format!("gitoodo-{millis}-{seq}")
}

fn center() -> Option<Retained<UNUserNotificationCenter>> {
    let bundled = std::env::current_exe().is_ok_and(|exe| is_bundle_executable(&exe));
    if !bundled {
        tracing::warn!(
            event = "notification_error",
            component = "notify",
            reason = "no_app_bundle",
            "system notifications need the app bundle"
        );
        return None;
    }
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

fn remember(permission: Permission) {
    let code = match permission {
        Permission::Granted => GRANTED,
        Permission::Denied => DENIED,
        Permission::Undecided => UNDECIDED,
        Permission::Unknown => UNKNOWN,
    };
    LAST.store(code, Ordering::Relaxed);
}

fn last() -> Permission {
    match LAST.load(Ordering::Relaxed) {
        GRANTED => Permission::Granted,
        DENIED => Permission::Denied,
        UNDECIDED => Permission::Undecided,
        _ => Permission::Unknown,
    }
}

/// Asks for alert and sound authorization and calls `then` with the answer (on a system queue;
/// directly with `Unknown` when there is no app bundle).
fn authorize(then: impl Fn(Permission) + 'static) {
    let Some(center) = center() else {
        then(Permission::Unknown);
        return;
    };
    let handler = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        let permission = Permission::from_request(granted.as_bool(), !error.is_null());
        remember(permission);
        tracing::debug!(
            event = "notification_permission",
            component = "notify",
            permission = ?permission
        );
        if permission == Permission::Unknown {
            tracing::warn!(
                event = "notification_error",
                component = "notify",
                reason = "authorization_failed",
                "the system did not answer the notification authorization"
            );
        }
        then(permission);
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &handler,
    );
}

/// Posts one notification when the user allowed them; its identifier carries `target`, so a click
/// opens it (`handle_clicks`). Reads the decision without asking: while undecided nothing is
/// posted and no prompt appears (#1215).
pub fn show(title: String, body: String, target: Option<NotifyTarget>) {
    let Some(center) = center() else {
        return;
    };
    gitoodo_scoped_folder::authorization(&center, move |authorization| {
        let permission = permission_of(authorization);
        remember(permission);
        match permission {
            Permission::Granted => post(&title, &body, target.as_ref()),
            Permission::Denied => tracing::info!(
                event = "notification_skipped",
                component = "notify",
                reason = "denied",
                "notifications are turned off for Gitoodo in the system settings"
            ),
            Permission::Undecided | Permission::Unknown => tracing::info!(
                event = "notification_skipped",
                component = "notify",
                reason = "undecided",
                "notifications are not allowed yet (Settings, Notifications, Allow notifications)"
            ),
        }
    });
}

/// The app's permission for one read of the system's decision.
const fn permission_of(authorization: gitoodo_scoped_folder::Authorization) -> Permission {
    match authorization {
        gitoodo_scoped_folder::Authorization::Allowed => Permission::Granted,
        gitoodo_scoped_folder::Authorization::Denied => Permission::Denied,
        gitoodo_scoped_folder::Authorization::NotDetermined => Permission::Undecided,
    }
}

fn post(title: &str, body: &str, target: Option<&NotifyTarget>) {
    let Some(center) = center() else {
        return;
    };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let id = with_target(
        &request_identifier(millis, SEQ.fetch_add(1, Ordering::Relaxed)),
        target,
    );
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&id),
        &content,
        None,
    );
    let done = RcBlock::new(|error: *mut NSError| {
        if !error.is_null() {
            tracing::warn!(
                event = "notification_error",
                component = "notify",
                reason = "rejected",
                permission = ?last(),
                "the system rejected a notification"
            );
        }
    });
    center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
}

/// Reports a click on one of Gitoodo's notifications to the app (#939): the notification center
/// tells its delegate, which hands over the request identifier with the target. Only from the
/// app bundle (the center needs it); the delegate stays for the life of the process.
pub fn handle_clicks<R: Runtime>(app: &AppHandle<R>) {
    let Some(center) = center() else {
        return;
    };
    let app = app.clone();
    let installed = gitoodo_scoped_folder::notification_clicks(
        &center,
        Box::new(move |identifier: String| {
            crate::notify_target::clicked(&app, target_of(&identifier));
        }),
    );
    if !installed {
        tracing::warn!(
            event = "notification_error",
            component = "notify",
            reason = "delegate_taken",
            "another notification delegate is already set"
        );
    }
}

/// The current decision without asking (no system prompt, #1215): undecided reads as `Undecided`.
/// For a page that only shows the state; the prompt belongs to a button the user clicks.
pub async fn status() -> Permission {
    let Some(rx) = read_status() else {
        return Permission::Unknown;
    };
    match tokio::time::timeout(ANSWER_TIMEOUT, rx).await {
        Ok(Ok(permission)) => permission,
        _ => last(),
    }
}

/// Starts the read; the center is not `Send`, so it stays out of the `async` caller.
fn read_status() -> Option<tokio::sync::oneshot::Receiver<Permission>> {
    let center = center()?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let slot = Mutex::new(Some(tx));
    gitoodo_scoped_folder::authorization(&center, move |authorization| {
        let permission = permission_of(authorization);
        remember(permission);
        if let Ok(mut slot) = slot.lock()
            && let Some(tx) = slot.take()
        {
            tx.send(permission).ok();
        }
    });
    Some(rx)
}

/// The system's current answer, or the last known one when it takes longer (prompt still open).
/// Shows the system prompt while undecided: call it only from a user's click.
pub async fn permission() -> Permission {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let slot = Mutex::new(Some(tx));
    authorize(move |permission| {
        if let Ok(mut slot) = slot.lock()
            && let Some(tx) = slot.take()
        {
            tx.send(permission).ok();
        }
    });
    match tokio::time::timeout(ANSWER_TIMEOUT, rx).await {
        Ok(Ok(permission)) => permission,
        _ => last(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_executable_inside_an_app_bundle_counts() {
        assert!(is_bundle_executable(Path::new(
            "/Applications/Gitoodo.app/Contents/MacOS/gitoodo-app"
        )));
        assert!(is_bundle_executable(Path::new(
            "/x/target/release/bundle/macos/Gitoodo.app/Contents/MacOS/gitoodo-app"
        )));
        assert!(!is_bundle_executable(Path::new(
            "/x/target/debug/gitoodo-app"
        )));
        assert!(!is_bundle_executable(Path::new(
            "/x/Gitoodo/Contents/MacOS/gitoodo-app"
        )));
        assert!(!is_bundle_executable(Path::new(
            "/x/Gitoodo.app/Contents/Resources/gitoodo"
        )));
        assert!(!is_bundle_executable(Path::new("gitoodo-app")));
    }

    #[test]
    fn identifiers_differ_within_one_millisecond() {
        assert_ne!(request_identifier(5, 0), request_identifier(5, 1));
        assert_eq!(request_identifier(5, 1), "gitoodo-5-1");
    }

    #[test]
    fn only_a_decision_of_the_user_lets_a_post_through() {
        use gitoodo_scoped_folder::Authorization;
        assert_eq!(permission_of(Authorization::Allowed), Permission::Granted);
        assert_eq!(permission_of(Authorization::Denied), Permission::Denied);
        assert_eq!(
            permission_of(Authorization::NotDetermined),
            Permission::Undecided
        );
    }

    #[test]
    fn last_answer_round_trips() {
        for permission in [
            Permission::Granted,
            Permission::Denied,
            Permission::Undecided,
            Permission::Unknown,
        ] {
            remember(permission);
            assert_eq!(last(), permission);
        }
    }
}
