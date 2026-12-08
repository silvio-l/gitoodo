//! Prompt automations in the settings (#351): list, switch, edit, delete and "run now". The app
//! only changes the local job file and leaves run requests; the dispatcher runs the jobs.

use gitoodo_core::automations::error::AutomationError;
use gitoodo_core::automations::overview::{
    JobView, RUN_NOW_DIR, overview, parse_job, request_run_now, run_now_requested,
};
use gitoodo_core::automations::prompt::{AutomationsConfig, RUNS_FILE, RunLog};
use gitoodo_core::automations::queue_jobs::retire_queue_jobs;
use gitoodo_core::automations::schedule::{STATE_FILE, SchedulerState};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::CONFIG_WRITE;

/// What the settings page asks for.
#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    List,
    SetEnabled {
        id: String,
        enabled: bool,
    },
    /// `original` names the job that is changed; `None` adds `job`. The job arrives as JSON
    /// text so a malformed schedule (cron, time) is a refusal, not a failed call.
    Save {
        original: Option<String>,
        job: String,
    },
    Delete {
        id: String,
    },
    RunNow {
        id: String,
    },
}

/// The jobs after the request, or why a change was refused: a code with its fields, which the app
/// words in the user's language (#1088).
#[derive(Debug, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Reply {
    Ok {
        /// The job file exists but is broken; the list is empty and changes are refused.
        config_error: Option<AutomationError>,
        jobs: Vec<JobView>,
    },
    Invalid {
        error: AutomationError,
    },
}

/// Lists the automations, after applying `request`. `offset_minutes` is the local UTC offset of
/// the frontend, used for the next run of jobs the dispatcher has not planned yet.
#[tauri::command]
pub fn automations(
    state: State<'_, AppState>,
    request: Request,
    offset_minutes: i32,
) -> Result<Reply, CmdError> {
    let state_dir = gitoodo_core::paths::state_dir().map_err(|e| CmdError::Store(e.to_string()))?;
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Once after the update, also before the dispatcher's next pass: jobs that work the queue are
    // switched off, the autopilot does that (#953). A broken file shows below and is retried.
    let _ = retire_queue_jobs(state.dir(), &state_dir);
    let config = match AutomationsConfig::load(state.dir()) {
        Ok(config) => config,
        Err(error) if matches!(request, Request::List) => {
            return Ok(Reply::Ok {
                config_error: Some(error),
                jobs: Vec::new(),
            });
        }
        Err(error) => return Ok(Reply::Invalid { error }),
    };
    let config = match apply(config, request, state.dir(), &state_dir) {
        Ok(config) => config,
        Err(error) => return Ok(Reply::Invalid { error }),
    };
    let now = time::OffsetDateTime::now_utc();
    let offset = time::UtcOffset::from_whole_seconds(offset_minutes.saturating_mul(60))
        .unwrap_or(time::UtcOffset::UTC);
    let jobs = overview(
        &config,
        &SchedulerState::load(&state_dir.join(STATE_FILE)),
        &RunLog::load(&state_dir.join(RUNS_FILE)),
        &run_now_requested(&state_dir),
        now,
        offset,
    );
    Ok(Reply::Ok {
        config_error: None,
        jobs,
    })
}

fn apply(
    mut config: AutomationsConfig,
    request: Request,
    config_dir: &std::path::Path,
    state_dir: &std::path::Path,
) -> Result<AutomationsConfig, AutomationError> {
    match request {
        Request::List => return Ok(config),
        Request::SetEnabled { id, enabled } => config.set_enabled(&id, enabled)?,
        Request::Save { original, job } => {
            config.apply_edit(original.as_deref(), parse_job(&job)?)?;
        }
        Request::Delete { id } => config.remove(&id)?,
        Request::RunNow { id } => {
            // Only an enabled job is scheduled, so only that one can be run by the dispatcher.
            if !config.scheduled().iter().any(|j| j.id == id) {
                return Err(AutomationError::NotEnabled { id });
            }
            request_run_now(state_dir, &id)
                .map_err(|_| AutomationError::StateUnwritable { file: RUN_NOW_DIR })?;
            return Ok(config);
        }
    }
    config.save(config_dir)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use gitoodo_core::automations::prompt::JobConfig;

    use super::*;

    #[test]
    fn requests_parse_from_the_frontend_shape() {
        let parse = |json: &str| serde_json::from_str::<Request>(json).unwrap();
        assert!(matches!(parse(r#"{"action":"list"}"#), Request::List));
        assert!(matches!(
            parse(r#"{"action":"set_enabled","id":"tick","enabled":false}"#),
            Request::SetEnabled { enabled: false, .. }
        ));
        assert!(matches!(
            parse(r#"{"action":"save","original":null,"job":"{}"}"#),
            Request::Save { original: None, .. }
        ));
        assert!(matches!(
            parse(r#"{"action":"run_now","id":"x"}"#),
            Request::RunNow { .. }
        ));
    }

    #[test]
    fn run_now_is_refused_for_disabled_jobs_and_left_for_enabled_ones() {
        let config_dir = tempfile::tempdir().unwrap();
        let state_dir = tempfile::tempdir().unwrap();
        let job = |id: &str, enabled: bool| {
            serde_json::from_value::<JobConfig>(serde_json::json!({
                "id": id, "enabled": enabled, "schedule": {"kind": "daily", "at": "08:00"},
                "precheck": {"kind": "wake_digest"}, "prompt": "p", "directory": "~"
            }))
            .unwrap()
        };
        let config = AutomationsConfig {
            jobs: vec![job("on", true), job("off", false)],
        };
        let run = |id: &str| {
            apply(
                config.clone(),
                Request::RunNow { id: id.into() },
                config_dir.path(),
                state_dir.path(),
            )
        };
        assert!(run("off").is_err());
        assert!(run("on").is_ok());
        assert_eq!(
            run_now_requested(state_dir.path()),
            BTreeSet::from(["on".to_owned()])
        );
        let bad = apply(
            config.clone(),
            Request::Save {
                original: None,
                job: r#"{"id":"x","schedule":{"kind":"cron","expr":"nope"}}"#.into(),
            },
            config_dir.path(),
            state_dir.path(),
        );
        assert!(bad.is_err());
    }
}
