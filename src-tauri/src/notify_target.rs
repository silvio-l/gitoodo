//! Where a click on a system notification leads (#939). Every notification may carry a
//! [`NotifyTarget`]; the platform hands it back on a click (macOS: the request identifier, see
//! `notify_macos`; MSIX: the toast's launch arguments, see `notify_windows`). The app then comes
//! forward, keeps the target until the window took it ([`take_notification_target`]) and tells
//! the window through [`EVENT_NOTIFICATION_OPEN`], so a window that starts only now still finds it.
//! Direct Windows builds and Linux post through the notification plugin, which reports no click:
//! there a click only brings the app forward, as the system does by itself.

use serde::{Deserialize, Serialize};
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Emitter as _, Manager as _, Runtime, State};

/// Emitted (without payload) when a click on a notification left a target to open.
pub const EVENT_NOTIFICATION_OPEN: &str = "notification-open";

/// Separates the unique part of a macOS request identifier from the target it carries.
#[cfg(any(target_os = "macos", test))]
const TARGET_SEPARATOR: char = '|';

/// What a notification is about, as the window opens it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NotifyTarget {
    /// One question: its card, opened from "Fragen an mich".
    Question {
        account: String,
        repo: String,
        number: u64,
    },
    /// An issue or pull request: its repository's page with the item open.
    Item {
        account: String,
        repo: String,
        number: u64,
    },
    /// "Fragen an mich" itself (several new questions at once).
    Questions,
    /// Settings → worker machines.
    Hosts,
    /// The status page.
    Status,
    /// Settings → Storage: what fills the disk (#970).
    Storage,
    /// Settings → Permissions: the missing Full Disk Access (#2790).
    Permissions,
}

impl NotifyTarget {
    /// The target as one line of JSON (it carries no token, only names and numbers).
    #[must_use]
    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    #[must_use]
    pub fn decode(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

/// A macOS request identifier: the unique part, followed by the target when there is one, so the
/// click still knows it after the app was restarted.
#[cfg(any(target_os = "macos", test))]
#[must_use]
pub fn with_target(unique: &str, target: Option<&NotifyTarget>) -> String {
    match target {
        Some(target) => format!("{unique}{TARGET_SEPARATOR}{}", target.encode()),
        None => unique.to_owned(),
    }
}

/// The target carried by a request identifier from [`with_target`].
#[cfg(any(target_os = "macos", test))]
#[must_use]
pub fn target_of(identifier: &str) -> Option<NotifyTarget> {
    let (_, json) = identifier.split_once(TARGET_SEPARATOR)?;
    NotifyTarget::decode(json)
}

/// The target of the last clicked notification, until the window took it.
#[derive(Default)]
pub struct PendingTarget(Mutex<Option<NotifyTarget>>);

impl PendingTarget {
    fn put(&self, target: NotifyTarget) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(target);
    }

    fn take(&self) -> Option<NotifyTarget> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// A click on a notification: brings the app forward and, with a target, opens it there.
pub fn clicked<R: Runtime>(app: &AppHandle<R>, target: Option<NotifyTarget>) {
    tracing::info!(
        event = "notification_clicked",
        component = "notify",
        target = target.as_ref().map_or("none", kind_name)
    );
    if let Some(target) = target
        && let Some(pending) = app.try_state::<PendingTarget>()
    {
        pending.put(target);
    }
    let handle = app.clone();
    app.run_on_main_thread(move || {
        crate::tray::show_main(&handle);
        handle.emit(EVENT_NOTIFICATION_OPEN, ()).ok();
    })
    .ok();
}

/// Name of the target's kind for the log (never repository names or numbers).
fn kind_name(target: &NotifyTarget) -> &'static str {
    match target {
        NotifyTarget::Question { .. } => "question",
        NotifyTarget::Item { .. } => "item",
        NotifyTarget::Questions => "questions",
        NotifyTarget::Hosts => "hosts",
        NotifyTarget::Status => "status",
        NotifyTarget::Storage => "storage",
        NotifyTarget::Permissions => "permissions",
    }
}

/// The target of the last clicked notification, once: the window opens it on
/// [`EVENT_NOTIFICATION_OPEN`] and when it starts.
#[tauri::command]
pub fn take_notification_target(pending: State<'_, PendingTarget>) -> Option<NotifyTarget> {
    pending.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question() -> NotifyTarget {
        NotifyTarget::Question {
            account: "acc".into(),
            repo: "acme/garden".into(),
            number: 7,
        }
    }

    #[test]
    fn targets_serialize_for_the_window() {
        let json = serde_json::to_value(question()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"kind": "question", "account": "acc", "repo": "acme/garden", "number": 7})
        );
        assert_eq!(
            serde_json::to_value(NotifyTarget::Hosts).unwrap(),
            serde_json::json!({"kind": "hosts"})
        );
        assert_eq!(
            serde_json::to_value(NotifyTarget::Status).unwrap(),
            serde_json::json!({"kind": "status"})
        );
        assert_eq!(
            NotifyTarget::decode(r#"{"kind":"storage"}"#),
            Some(NotifyTarget::Storage)
        );
        assert_eq!(
            NotifyTarget::decode(r#"{"kind":"permissions"}"#),
            Some(NotifyTarget::Permissions)
        );
    }

    #[test]
    fn the_identifier_carries_the_target_through_a_click() {
        let id = with_target("gitoodo-5-1", Some(&question()));
        assert!(id.starts_with("gitoodo-5-1|"));
        assert_eq!(target_of(&id), Some(question()));
        let item = NotifyTarget::Item {
            account: "a".into(),
            repo: "group/sub/repo|x".into(),
            number: 3,
        };
        assert_eq!(target_of(&with_target("u", Some(&item))), Some(item));
        assert_eq!(with_target("gitoodo-5-2", None), "gitoodo-5-2");
        assert_eq!(target_of("gitoodo-5-2"), None);
        assert_eq!(target_of("gitoodo-5-2|not json"), None);
    }

    #[test]
    fn a_target_is_taken_once() {
        let pending = PendingTarget::default();
        pending.put(NotifyTarget::Status);
        pending.put(question());
        assert_eq!(pending.take(), Some(question()));
        assert_eq!(pending.take(), None);
    }
}
