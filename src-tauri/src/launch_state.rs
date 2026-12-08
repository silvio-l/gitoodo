//! The app start's service step, for the start dialog (#1421, `docs/startup.md`): at every app
//! start the app first brings its background services in line (`quit::spawn_launch`: an updated
//! binary is installed and the services restarted, stopped services come back). Until that step is
//! done, what the services wrote before belongs to the old run; once it restarted them, only what
//! they wrote since counts. The window reads this with `launch_state`.

use serde::Serialize;
use std::sync::{Mutex, PoisonError};

/// Where the service step of this app start stands; times in epoch milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LaunchState {
    /// When the step began.
    pub started_at: i64,
    /// When it ended; `None` while it runs.
    pub done_at: Option<i64>,
    /// When it (re)started services: their activity from before is the old run's. `None` when it
    /// left them as they were.
    pub restarted_at: Option<i64>,
}

static LAUNCH: Mutex<Option<LaunchState>> = Mutex::new(None);

fn now_ms() -> i64 {
    i64::try_from(time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000)
        .unwrap_or(i64::MAX)
}

fn set(state: LaunchState) {
    *LAUNCH.lock().unwrap_or_else(PoisonError::into_inner) = Some(state);
}

/// The step began now.
pub fn begin() {
    set(LaunchState {
        started_at: now_ms(),
        ..LaunchState::default()
    });
}

/// The step ended now; `restarted`: it started or restarted at least one service.
pub fn finish(restarted: bool) {
    let mut guard = LAUNCH.lock().unwrap_or_else(PoisonError::into_inner);
    let state = guard.get_or_insert_with(|| LaunchState {
        started_at: now_ms(),
        ..LaunchState::default()
    });
    *state = finished(*state, restarted, now_ms());
}

/// `state` ended at `now`.
fn finished(state: LaunchState, restarted: bool, now: i64) -> LaunchState {
    LaunchState {
        done_at: Some(now),
        restarted_at: restarted.then_some(state.started_at),
        ..state
    }
}

/// This build has no services (store): the step is over before it began.
pub fn none() {
    let now = now_ms();
    set(LaunchState {
        started_at: now,
        done_at: Some(now),
        restarted_at: None,
    });
}

/// The service step of this app start; `None` before it began.
#[tauri::command]
pub fn launch_state() -> Option<LaunchState> {
    *LAUNCH.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_counts_from_the_steps_begin() {
        let begun = LaunchState {
            started_at: 1_000,
            ..LaunchState::default()
        };
        assert_eq!(
            finished(begun, true, 5_000),
            LaunchState {
                started_at: 1_000,
                done_at: Some(5_000),
                restarted_at: Some(1_000),
            }
        );
        assert_eq!(finished(begun, false, 5_000).restarted_at, None);
    }

    #[test]
    fn the_window_reads_these_field_names() {
        let json = serde_json::to_value(LaunchState {
            started_at: 1,
            done_at: None,
            restarted_at: Some(1),
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "started_at": 1, "done_at": null, "restarted_at": 1 })
        );
    }
}
