//! Chat notification commands and the hook after each poll.
//!
//! The webhook URL enters through `set_chat_webhook`, goes straight into the keychain and is
//! never returned: the webview only learns whether one is configured. Errors are categories.

use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::chat::{
    self, ChatError, ChatKind, Limits, Notifier, WebhookUrl, load_webhook, send_test_message,
};
use gitoodo_core::secrets::SecretStore;
use gitoodo_core::sync::QuestionEntry;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Manager as _, Runtime, State};
use time::OffsetDateTime;

/// Managed state: the reported-question bookkeeping and where the webhook secret lives.
pub struct ChatState {
    notifier: Arc<Notifier>,
    secrets: Arc<dyn SecretStore>,
}

/// What the webview may know about the webhook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ChatStatus {
    pub configured: bool,
}

impl ChatState {
    /// # Errors
    /// Unreadable state file from a newer app version.
    pub fn load(dir: PathBuf) -> Result<Self, gitoodo_core::store::StoreError> {
        Self::with_store(dir, Arc::new(crate::keychain::store()))
    }

    fn with_store(
        dir: PathBuf,
        secrets: Arc<dyn SecretStore>,
    ) -> Result<Self, gitoodo_core::store::StoreError> {
        Ok(Self {
            notifier: Arc::new(Notifier::load(dir, Limits::default())?),
            secrets,
        })
    }

    fn webhook(&self) -> Result<Option<WebhookUrl>, CmdError> {
        load_webhook(self.secrets.as_ref()).map_err(map)
    }

    /// Forgets the reported ids of a removed account.
    pub fn forget_account(&self, account: &str) {
        self.notifier.forget_account(account);
    }
}

/// Category only: the text of a [`ChatError`] never contains the URL, and neither does this.
fn map(error: ChatError) -> CmdError {
    CmdError::Chat(error.category().to_owned())
}

/// Announces a forwarded question (#704) in the team chat, mentioning the new person. Does
/// nothing while the feature is off or no webhook is stored; never blocks the caller.
pub fn after_forward<R: Runtime>(app: &AppHandle<R>, account: &str, notice: chat::ForwardNotice) {
    let config = app.state::<AppState>().snapshot().chat;
    if !config.enabled {
        return;
    }
    let state = app.state::<ChatState>();
    let Ok(Some(url)) = state.webhook() else {
        return;
    };
    let notifier = Arc::clone(&state.notifier);
    let account = account.to_owned();
    let texts = crate::texts::current(app).chat();
    tauri::async_runtime::spawn(async move {
        notifier
            .notify_forward(
                &account,
                &notice,
                &config,
                &url,
                OffsetDateTime::now_utc(),
                &texts,
            )
            .await;
    });
}

/// Called after a successful poll: announces questions not reported before. Does nothing while
/// the feature is off or no webhook is stored; never blocks the poll loop.
pub fn after_poll<R: Runtime>(app: &AppHandle<R>, account: &str, entries: Vec<QuestionEntry>) {
    let config = app.state::<AppState>().snapshot().chat;
    if !config.enabled {
        return;
    }
    let state = app.state::<ChatState>();
    let Ok(Some(url)) = state.webhook() else {
        return;
    };
    let notifier = Arc::clone(&state.notifier);
    let account = account.to_owned();
    let texts = crate::texts::current(app).chat();
    tauri::async_runtime::spawn(async move {
        notifier
            .notify_new(
                &account,
                &entries,
                &config,
                &url,
                OffsetDateTime::now_utc(),
                &texts,
            )
            .await;
    });
}

#[tauri::command]
pub fn get_chat_status(state: State<'_, ChatState>) -> Result<ChatStatus, CmdError> {
    Ok(ChatStatus {
        configured: state.webhook()?.is_some(),
    })
}

/// Stores the webhook URL in the keychain. The URL is not echoed back.
#[tauri::command]
pub fn set_chat_webhook(state: State<'_, ChatState>, url: String) -> Result<ChatStatus, CmdError> {
    chat::save_webhook(state.secrets.as_ref(), &url).map_err(map)?;
    tracing::info!(
        target: gitoodo_core::logging::AUDIT_TARGET,
        event = "chat_webhook_set",
        "chat webhook stored"
    );
    Ok(ChatStatus { configured: true })
}

#[tauri::command]
pub fn clear_chat_webhook(state: State<'_, ChatState>) -> Result<ChatStatus, CmdError> {
    chat::clear_webhook(state.secrets.as_ref()).map_err(map)?;
    tracing::info!(
        target: gitoodo_core::logging::AUDIT_TARGET,
        event = "chat_webhook_cleared",
        "chat webhook removed"
    );
    Ok(ChatStatus { configured: false })
}

/// Sends the fixed test message to the stored webhook in the given payload format.
#[tauri::command]
pub async fn send_chat_test(
    state: State<'_, ChatState>,
    texts: State<'_, crate::texts::TextsState>,
    kind: ChatKind,
) -> Result<(), CmdError> {
    let url = state
        .webhook()?
        .ok_or_else(|| map(ChatError::NotConfigured))?;
    let texts = texts.snapshot().chat();
    send_test_message(&url, kind, &texts).await.map_err(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::secrets::MemoryStore;

    const SECRET: &str = "https://hooks.test/services/SUPERSECRETTOKEN";

    #[test]
    fn status_reveals_only_whether_a_webhook_exists() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::new());
        let state = ChatState::with_store(dir.path().to_path_buf(), store.clone()).unwrap();
        assert!(state.webhook().unwrap().is_none());
        chat::save_webhook(store.as_ref(), SECRET).unwrap();
        assert!(state.webhook().unwrap().is_some());
        let json = serde_json::to_string(&ChatStatus { configured: true }).unwrap();
        assert!(!json.contains("SUPERSECRETTOKEN"));
    }

    #[test]
    fn errors_reach_the_webview_as_category_without_url() {
        let invalid = map(ChatError::Invalid);
        let json = serde_json::to_value(&invalid).unwrap();
        assert_eq!(json["kind"], "chat");
        assert_eq!(json["message"], "invalid");
        let status = serde_json::to_string(&map(ChatError::Status(500))).unwrap();
        assert!(!status.contains("SUPERSECRETTOKEN"));
    }
}
