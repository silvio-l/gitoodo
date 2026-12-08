//! Why the automations could not be loaded, changed or saved (#1088). Each case has a stable
//! `code` and its fields; the app words it in the user's language, the English text is for logs
//! and the command line.

use serde::Serialize;

use super::prompt::CONFIG_FILE;
use super::schedule::ScheduleError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum AutomationError {
    /// The job file is no valid JSON of jobs.
    #[error("invalid {CONFIG_FILE}")]
    ConfigInvalid,
    #[error("cannot read {CONFIG_FILE}")]
    ConfigUnreadable,
    #[error("cannot write {CONFIG_FILE}")]
    ConfigUnwritable,
    /// A state file next to the job file (run requests, the retirement marker).
    #[error("cannot write {file}")]
    StateUnwritable { file: &'static str },
    #[error("job ids must be unique and not empty")]
    IdsNotUnique,
    #[error("{id}: {schedule}")]
    Schedule { id: String, schedule: ScheduleError },
    #[error("{id}: prompt and directory are required")]
    Required { id: String },
    #[error("{id}: the shell precheck is empty")]
    ShellEmpty { id: String },
    #[error("{id}: the event trigger needs account, repo, events and a rate above zero")]
    EventIncomplete { id: String },
    #[error("{id}: no such automation")]
    Unknown { id: String },
    #[error(
        "{id}: the autopilot works the queue; an automation only reports and never calls gitoodo next"
    )]
    WorksQueue { id: String },
    #[error("the id of an automation cannot be changed")]
    IdChanged,
    #[error("only the built-in precheck can be set in the app")]
    PrecheckFixed,
    /// The app sent no valid job; `schedule` names the cause where it is the schedule.
    #[error("invalid automation{}", schedule_suffix(.schedule))]
    JobInvalid { schedule: Option<ScheduleError> },
    #[error("{id}: only an enabled automation can run")]
    NotEnabled { id: String },
}

fn schedule_suffix(schedule: &Option<ScheduleError>) -> String {
    schedule
        .as_ref()
        .map(|s| format!(": {s}"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_travel_as_a_code_with_their_fields() {
        let err = AutomationError::Schedule {
            id: "tick".into(),
            schedule: ScheduleError::CronFields { count: 3 },
        };
        assert_eq!(
            serde_json::to_value(&err).unwrap(),
            serde_json::json!({
                "code": "schedule",
                "id": "tick",
                "schedule": { "code": "cron_fields", "count": 3 }
            })
        );
        assert_eq!(
            err.to_string(),
            "tick: invalid schedule: cron needs 5 fields, got 3"
        );
        assert_eq!(
            serde_json::to_value(AutomationError::ConfigInvalid).unwrap(),
            serde_json::json!({ "code": "config_invalid" })
        );
    }
}
