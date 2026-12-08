//! Local deadline reminder after each poll: one system notification per question, never posted
//! to the forge. What was already reminded survives restarts (`reminders.json`).

use crate::commands::AppState;
use gitoodo_core::reminder::{DueReminder, ReminderState};
use gitoodo_core::store::reminder::{load_reminders, save_reminders};
use gitoodo_core::sync::QuestionEntry;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Manager as _, Runtime};
use time::{OffsetDateTime, UtcOffset};

/// Managed state: the reminded questions and the local UTC offset taken once at startup.
pub struct ReminderStore {
    dir: PathBuf,
    state: Mutex<ReminderState>,
    offset: UtcOffset,
}

impl ReminderStore {
    /// `offset` is the local UTC offset; deadlines end at local midnight.
    ///
    /// # Errors
    /// Unreadable state file from a newer app version.
    pub fn load(dir: PathBuf, offset: UtcOffset) -> Result<Self, gitoodo_core::store::StoreError> {
        Ok(Self {
            state: Mutex::new(load_reminders(&dir)?),
            dir,
            offset,
        })
    }

    /// Reminders due now for `account`; the state is saved when it changed.
    fn due(
        &self,
        account: &str,
        entries: &[QuestionEntry],
        config: gitoodo_core::reminder::ReminderConfig,
    ) -> Vec<DueReminder> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let before = state.clone();
        let due = state.collect_due(account, entries, config, now(), self.offset);
        if *state != before
            && let Err(err) = save_reminders(&self.dir, &state)
        {
            tracing::warn!(event = "reminder_save_error", component = "reminder", error = %err);
        }
        due
    }

    /// Forgets the reminders of a removed account.
    pub fn forget_account(&self, account: &str) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.accounts.remove(account).is_some() {
            save_reminders(&self.dir, &state).ok();
        }
    }
}

/// The local UTC offset; UTC when the system does not tell. Call before other threads start.
#[must_use]
pub fn local_offset() -> UtcOffset {
    UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC)
}

/// Called after a successful poll with the open questions to me (locally answered ones removed).
/// The current time; the test access build can run ahead (`test_access::clock_shift`).
fn now() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    #[cfg(feature = "test-access")]
    let now = now + crate::test_access::clock_shift();
    now
}

pub fn after_poll<R: Runtime>(app: &AppHandle<R>, account: &str, entries: &[QuestionEntry]) {
    let config = app.state::<AppState>().snapshot().reminder;
    if !config.enabled {
        return;
    }
    let due = app.state::<ReminderStore>().due(account, entries, config);
    if due.is_empty() {
        return;
    }
    let texts = crate::texts::current(app);
    for item in due {
        let body = format!(
            "{}#{} · {}: {}",
            item.repo,
            texts.number(item.number),
            texts.chat_due,
            texts.number(&item.deadline)
        );
        let target = crate::notify_target::NotifyTarget::Question {
            account: account.to_owned(),
            repo: item.repo.clone(),
            number: item.number,
        };
        crate::notify::show(app, texts.reminder_title.clone(), body, Some(target));
    }
}
