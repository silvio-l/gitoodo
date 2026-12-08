//! Feedback delivery through the mail relay (#206). The logic (request, outbox, backoff,
//! cooldown) lives in `gitoodo_core::feedback`; this file wires it to commands, a retry loop and
//! the event for the dialog. The message text is never logged.

use crate::error::CmdError;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use gitoodo_core::feedback::{
    Attachment, InvalidAttachment, MAX_ATTACHMENT_BYTES, Message, OutboxStore, RelayConfig, Status,
    Submit, now_secs,
};
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter as _, Manager as _, State};

const EVENT_OUTBOX: &str = "feedback-outbox";
const RETRY_TICK: Duration = Duration::from_secs(30);
/// A file larger than this is not even read: metadata never makes up the difference to the
/// 4 MB the screenshots may have together.
const MAX_SOURCE_BYTES: usize = 4 * MAX_ATTACHMENT_BYTES;

/// Managed state: the outbox, shared with the retry loop.
pub struct FeedbackState(Arc<OutboxStore>);

impl FeedbackState {
    #[must_use]
    pub fn load(dir: &std::path::Path) -> Self {
        Self(Arc::new(OutboxStore::load(dir)))
    }
}

/// Retries due messages now and then, so a message queued offline is delivered without the user
/// doing anything (also across an app restart, the outbox is on disk).
pub fn start_retry_loop(app: &AppHandle) {
    let store = Arc::clone(&app.state::<FeedbackState>().0);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(RETRY_TICK);
        loop {
            interval.tick().await;
            for change in store.tick(now_secs()).await {
                app.emit(EVENT_OUTBOX, change).ok();
            }
        }
    });
}

/// The release sender `gitoodo` becomes `gitoodo-test` in a debug build, so a dev or test build
/// that missed the frontend's choice still lands as `[TEST][Gitoodo]` in the mailbox.
fn app_sender(sender: &str, debug: bool) -> &str {
    if debug && sender == "gitoodo" {
        "gitoodo-test"
    } else {
        sender
    }
}

/// The feedback relay of this build, as `src/core/buildConfig.ts` names it for the window's
/// dialog (`VITE_FEEDBACK_RELAY_URL`, `VITE_FEEDBACK_SENDER`, `VITE_TEST_ACCESS` at build time,
/// the same default; a test keeps the two equal). An empty relay address hides feedback.
const DEFAULT_RELAY_URL: &str = "https://relay.silvio-und-maik.de";

fn build_relay(url: Option<&str>, sender: Option<&str>, test_access: bool) -> Option<RelayConfig> {
    let url = url.map_or(DEFAULT_RELAY_URL, str::trim);
    if url.is_empty() {
        return None;
    }
    let fallback = if test_access {
        "gitoodo-test"
    } else {
        "gitoodo"
    };
    let sender = sender
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    RelayConfig::parse(url, app_sender(sender, cfg!(debug_assertions))).ok()
}

/// The relay the desktop sends a paired phone's feedback through (#2116), `None` when this build
/// has none: then the phone is not offered feedback.
pub fn phone_relay() -> Option<RelayConfig> {
    build_relay(
        option_env!("VITE_FEEDBACK_RELAY_URL"),
        option_env!("VITE_FEEDBACK_SENDER"),
        option_env!("VITE_TEST_ACCESS") == Some("1"),
    )
}

/// Sends a paired phone's message (#2116) the way the dialog sends one: the same relay, outbox,
/// retries and cooldown. `None` when this build has no relay.
pub async fn submit_for_phone<R: tauri::Runtime>(
    app: &AppHandle<R>,
    message: Message,
) -> Option<Result<Submit, gitoodo_core::feedback::InvalidMessage>> {
    let config = phone_relay()?;
    let store = Arc::clone(&app.state::<FeedbackState>().0);
    Some(store.submit(&config, message, now_secs()).await)
}

/// Sends one message: cooldown, one attempt, then accepted, queued (outbox) or refused.
///
/// # Errors
/// A relay setting or a message the relay could never accept (nothing was sent).
#[tauri::command]
pub async fn feedback_submit(
    state: State<'_, FeedbackState>,
    relay_url: String,
    sender: String,
    message: Message,
) -> Result<Submit, CmdError> {
    let config = RelayConfig::parse(&relay_url, app_sender(&sender, cfg!(debug_assertions)))
        .map_err(|err| CmdError::InvalidFeedback(err.to_string()))?;
    let store = Arc::clone(&state.0);
    let result = store.submit(&config, message, now_secs()).await;
    result.map_err(|err| CmdError::InvalidFeedback(err.to_string()))
}

/// A screenshot the user picked, dropped or pasted (#207), cleaned of metadata, or why not.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Attached {
    Ok {
        attachment: Attachment,
        /// Bytes of the cleaned image, for the limit shown in the dialog.
        size: usize,
    },
    Invalid {
        reason: InvalidAttachment,
    },
}

fn attach(bytes: &[u8]) -> Attached {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Attached::Invalid {
            reason: InvalidAttachment::TooLarge,
        };
    }
    match Attachment::from_image(bytes, 0) {
        Ok(attachment) => Attached::Ok {
            size: attachment.size(),
            attachment,
        },
        Err(reason) => Attached::Invalid { reason },
    }
}

/// Takes an image the dialog read (file picker, paste; standard Base64) and returns it cleaned
/// of metadata, exactly as it will be sent, so the preview shows what leaves the app.
#[tauri::command]
pub fn feedback_attach_image(data: String) -> Attached {
    if data.len() > MAX_SOURCE_BYTES / 3 * 4 + 4 {
        return Attached::Invalid {
            reason: InvalidAttachment::TooLarge,
        };
    }
    STANDARD.decode(data.as_bytes()).map_or(
        Attached::Invalid {
            reason: InvalidAttachment::Damaged,
        },
        |bytes| attach(&bytes),
    )
}

/// Takes an image file dropped on the window (the webview hands drops to the shell as paths).
/// The file is only read when it is small enough; only PNG and JPEG content is taken.
#[tauri::command]
pub async fn feedback_attach_file(path: String) -> Attached {
    tauri::async_runtime::spawn_blocking(move || {
        let path = std::path::PathBuf::from(path);
        let too_large = std::fs::metadata(&path)
            .map(|m| !m.is_file() || m.len() > MAX_SOURCE_BYTES as u64)
            .unwrap_or(true);
        if too_large {
            let reason = if path.is_file() {
                InvalidAttachment::TooLarge
            } else {
                InvalidAttachment::Format
            };
            return Attached::Invalid { reason };
        }
        std::fs::read(&path).map_or(
            Attached::Invalid {
                reason: InvalidAttachment::Damaged,
            },
            |bytes| attach(&bytes),
        )
    })
    .await
    .unwrap_or(Attached::Invalid {
        reason: InvalidAttachment::Damaged,
    })
}

/// The screenshots of a message still waiting in the outbox (empty otherwise).
#[tauri::command]
pub fn feedback_pending_attachments(
    state: State<'_, FeedbackState>,
    id: String,
) -> Vec<Attachment> {
    state.0.pending_attachments(&id)
}

/// Where a message stands now (`None` when the app does not know it, e.g. after a long time).
#[tauri::command]
pub fn feedback_status(state: State<'_, FeedbackState>, id: String) -> Option<Status> {
    state.0.status(&id)
}

#[cfg(test)]
mod tests {
    use super::{
        Attached, DEFAULT_RELAY_URL, InvalidAttachment, app_sender, attach, build_relay,
        feedback_attach_image,
    };

    #[test]
    fn the_dialog_gets_a_reason_for_every_refused_image() {
        assert_eq!(
            attach(b"GIF89a"),
            Attached::Invalid {
                reason: InvalidAttachment::Format
            }
        );
        assert_eq!(
            feedback_attach_image("not base64!".to_owned()),
            Attached::Invalid {
                reason: InvalidAttachment::Damaged
            }
        );
        assert_eq!(
            feedback_attach_image("A".repeat(30 * 1024 * 1024)),
            Attached::Invalid {
                reason: InvalidAttachment::TooLarge
            }
        );
    }

    #[test]
    fn the_phones_relay_is_the_windows_relay() {
        // The window's dialog reads its default from the build config; both must name one relay.
        let config = include_str!("../../src/core/buildConfig.ts");
        assert!(config.contains(&format!("\"{DEFAULT_RELAY_URL}\"")));
        assert!(build_relay(None, None, false).is_some());
        assert!(build_relay(Some(" "), None, false).is_none());
        assert!(build_relay(Some("http://relay.example"), None, false).is_none());
        let own = build_relay(Some("https://relay.example"), Some("acme"), false).unwrap();
        assert_eq!(own.sender(), "acme");
        let test = build_relay(None, Some(""), true).unwrap();
        assert_eq!(test.sender(), "gitoodo-test");
    }

    #[test]
    fn debug_builds_send_as_the_test_sender() {
        assert_eq!(app_sender("gitoodo", true), "gitoodo-test");
        assert_eq!(app_sender("gitoodo", false), "gitoodo");
        assert_eq!(app_sender("gitoodo-test", false), "gitoodo-test");
        assert_eq!(app_sender("acme", true), "acme");
    }
}
