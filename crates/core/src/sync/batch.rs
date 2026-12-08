//! Settings changes bundled into one sync (#755). The onboarding saves the settings after nearly
//! every click; each save used to restart every account loop, and each restart began a full sync
//! at once (10 syncs of one account in two minutes). Now a save only records the change; once no
//! further change came for [`SETTINGS_DEBOUNCE`], the last one applies it, for all of them.
//!
//! Applying is a wake of the running loops, not a restart: a wake during a sync is kept until that
//! sync ends and then starts exactly one more, so per account at most one sync runs at a time and
//! a burst of changes costs one follow-up sync. Only a changed interval or notification choice,
//! which a loop reads when it starts, restarts the loops.

use std::sync::Mutex;
use std::time::Duration;

/// Quiet time after the last settings change before it is applied.
pub const SETTINGS_DEBOUNCE: Duration = Duration::from_secs(2);

/// What a settled burst of settings changes asks of the account loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Apply {
    /// Poll again with the new settings (a wake; a running sync finishes first).
    Wake,
    /// Restart the loops: the interval or the notification choice changed.
    Restart,
}

/// Collects settings changes until they settle.
#[derive(Debug, Default)]
pub struct SettingsBatch {
    /// Generation of the latest change and whether any change in the burst needs a restart.
    state: Mutex<(u64, bool)>,
}

impl SettingsBatch {
    /// Records one change and waits `quiet`. Returns what to apply when no later change came in
    /// the meantime (the later change's own call applies the whole burst), else `None`.
    pub async fn settle(&self, restart: bool, quiet: Duration) -> Option<Apply> {
        let mine = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.0 = state.0.wrapping_add(1);
            state.1 |= restart;
            state.0
        };
        tokio::time::sleep(quiet).await;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.0 != mine {
            return None;
        }
        let restart = std::mem::take(&mut state.1);
        Some(if restart { Apply::Restart } else { Apply::Wake })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::AccountSeen;
    use crate::sync::{ControlHandles, LoopConfig, Snapshot, run_account_loop};
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[tokio::test(start_paused = true)]
    async fn a_burst_of_changes_settles_once_and_keeps_a_restart() {
        let batch = Arc::new(SettingsBatch::default());
        let mut calls = Vec::new();
        for (i, restart) in [false, true, false].into_iter().enumerate() {
            let batch = Arc::clone(&batch);
            calls.push(tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(500 * i as u64)).await;
                batch.settle(restart, SETTINGS_DEBOUNCE).await
            }));
        }
        let mut results = Vec::new();
        for call in calls {
            results.push(call.await.unwrap());
        }
        assert_eq!(results, [None, None, Some(Apply::Restart)]);
        // The next burst starts clean.
        assert_eq!(
            batch.settle(false, SETTINGS_DEBOUNCE).await,
            Some(Apply::Wake)
        );
    }

    /// #755: the onboarding saves the settings ten times while the first sync of the account is
    /// still running. At most one sync runs at a time, and the burst adds one sync, not ten.
    #[tokio::test(start_paused = true)]
    async fn onboarding_saves_never_run_two_syncs_of_one_account_at_once() {
        let control = ControlHandles::default();
        let running = Arc::new(AtomicU32::new(0));
        let most = Arc::new(AtomicU32::new(0));
        let total = Arc::new(AtomicU32::new(0));
        let (r, m, t) = (Arc::clone(&running), Arc::clone(&most), Arc::clone(&total));
        let looped = tokio::spawn(run_account_loop(
            LoopConfig {
                account: "a".into(),
                host: "forge.test".into(),
                interval: Duration::from_secs(600),
                enabled: BTreeSet::new(),
            },
            AccountSeen::default(),
            move |_| {
                let (r, m, t) = (Arc::clone(&r), Arc::clone(&m), Arc::clone(&t));
                async move {
                    let now = r.fetch_add(1, Ordering::SeqCst) + 1;
                    m.fetch_max(now, Ordering::SeqCst);
                    t.fetch_add(1, Ordering::SeqCst);
                    // A full sync of a large account.
                    tokio::time::sleep(Duration::from_secs(8)).await;
                    r.fetch_sub(1, Ordering::SeqCst);
                    Ok(Snapshot::default())
                }
            },
            |_, _, _| {},
            control.clone(),
        ));
        // Ten saves, 300 ms apart, while the first sync runs; each one goes through the batch.
        let batch = Arc::new(SettingsBatch::default());
        let mut saves = Vec::new();
        for i in 0..10u64 {
            let (batch, wake) = (Arc::clone(&batch), Arc::clone(&control.wake));
            saves.push(tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(300 * i)).await;
                if batch.settle(false, SETTINGS_DEBOUNCE).await == Some(Apply::Wake) {
                    wake.notify_one();
                }
            }));
        }
        for save in saves {
            save.await.unwrap();
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
        control.stop.notify_one();
        looped.await.unwrap();
        assert_eq!(most.load(Ordering::SeqCst), 1, "never two syncs at once");
        assert_eq!(
            total.load(Ordering::SeqCst),
            2,
            "the first sync and one follow-up for the whole burst"
        );
    }
}
