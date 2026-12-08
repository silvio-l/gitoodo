//! What the app shows and changes of the prompt automations (#351): one view per job from the
//! config, the scheduler state and the run history, the edits the app may make to the config, and
//! the "run now" requests it leaves for the dispatcher.
//!
//! The app never runs a job itself: a request is a file in [`RUN_NOW_DIR`] that the dispatcher
//! picks up on its next automation pass. Shell and event prechecks come from the local file only;
//! an edit from the app keeps them as they are.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use serde::Serialize;
use time::{OffsetDateTime, UtcOffset};

use super::error::AutomationError;
use super::prompt::{
    AutomationsConfig, CONFIG_FILE, JobConfig, Precheck, RunLog, RunOutcome, RunRecord,
};
use super::queue_jobs::works_queue;
use super::schedule::{CronExpr, ScheduleError, SchedulerState, TimeOfDay, next_run};
use crate::dispatcher_rpc::{decode_hex, encode_hex};

/// Folder inside [`crate::paths::state_dir`] with one file per pending "run now" request, named
/// after the hex-encoded job id (idempotent, no shared file to race on).
pub const RUN_NOW_DIR: &str = "automation-run-now";

/// Leaves a "run now" request for the dispatcher.
///
/// # Errors
/// The request folder cannot be written.
pub fn request_run_now(state_dir: &Path, id: &str) -> io::Result<()> {
    let dir = state_dir.join(RUN_NOW_DIR);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(encode_hex(id.as_bytes())), b"")
}

fn requests(state_dir: &Path) -> Vec<(std::path::PathBuf, Option<String>)> {
    let Ok(entries) = std::fs::read_dir(state_dir.join(RUN_NOW_DIR)) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| {
            let id = entry
                .file_name()
                .to_str()
                .and_then(decode_hex)
                .and_then(|bytes| String::from_utf8(bytes).ok());
            (entry.path(), id)
        })
        .collect()
}

/// Job ids with a pending request.
#[must_use]
pub fn run_now_requested(state_dir: &Path) -> BTreeSet<String> {
    requests(state_dir)
        .into_iter()
        .filter_map(|(_, id)| id)
        .collect()
}

/// Takes the pending requests (removes their files); names that are no hex-encoded id are removed
/// and skipped.
#[must_use]
pub fn take_run_now(state_dir: &Path) -> Vec<String> {
    let mut ids = BTreeSet::new();
    for (path, id) in requests(state_dir) {
        // A request that cannot be removed would run on every pass; it is dropped instead.
        if std::fs::remove_file(&path).is_ok()
            && let Some(id) = id
        {
            ids.insert(id);
        }
    }
    ids.into_iter().collect()
}

/// One job as the app lists it; times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobView {
    pub job: JobConfig,
    pub last_run: Option<i64>,
    /// The planned retry, else the next regular slot; for an enabled job the scheduler has not
    /// seen yet, the slot it will get.
    pub next_run: Option<i64>,
    /// `next_run` is a retry after a failure.
    pub retrying: bool,
    /// Failed attempts in the current streak.
    pub attempts: u32,
    /// The newest run record.
    pub last: Option<RunRecord>,
    /// The report of the current failure streak (`notify` set) while no run succeeded since.
    pub failure: Option<RunRecord>,
    /// A "run now" request waits for the dispatcher.
    pub run_requested: bool,
    /// The prompt works the queue: the autopilot does that, so the job stays off (#953).
    pub replaced: bool,
}

/// The view of every configured job, in config order.
#[must_use]
pub fn overview(
    config: &AutomationsConfig,
    state: &SchedulerState,
    log: &RunLog,
    requested: &BTreeSet<String>,
    now: OffsetDateTime,
    offset: UtcOffset,
) -> Vec<JobView> {
    config
        .jobs
        .iter()
        .map(|job| {
            let st = state.jobs.get(&job.id).filter(|_| job.enabled);
            let now_s = now.unix_timestamp();
            let schedule_changed = st
                .and_then(|s| s.schedule.as_ref())
                .is_some_and(|saved| saved != &job.schedule);
            let retry_out_of_window = st
                .and_then(|s| s.retry_at)
                .is_some_and(|at| at <= now_s && !job.schedule.allows(now, offset));
            let active = st.filter(|_| !schedule_changed && !retry_out_of_window);
            let planned = active.and_then(|s| {
                s.retry_at.or_else(|| {
                    s.next_run
                        .filter(|&n| n > now_s || job.schedule.allows(now, offset))
                })
            });
            let preview = || {
                next_run(&job.schedule, now, offset)
                    .filter(|_| job.enabled)
                    .map(OffsetDateTime::unix_timestamp)
            };
            let records = log.recent(Some(&job.id), usize::MAX);
            JobView {
                last_run: st
                    .and_then(|s| s.last_run)
                    .or_else(|| records.first().map(|r| r.at)),
                next_run: planned.or_else(preview),
                retrying: active.is_some_and(|s| s.retry_at.is_some()),
                attempts: active.map_or(0, |s| s.attempts),
                last: records.first().map(|r| (*r).clone()),
                failure: open_failure(&records),
                run_requested: requested.contains(&job.id),
                replaced: works_queue(&job.prompt),
                job: job.clone(),
            }
        })
        .collect()
}

/// The reported give-up of the current streak; a later success or "no hit" closes it.
fn open_failure(newest_first: &[&RunRecord]) -> Option<RunRecord> {
    for record in newest_first {
        match record.outcome {
            RunOutcome::NoHit | RunOutcome::Succeeded => return None,
            _ if record.notify => return Some((*record).clone()),
            _ => {}
        }
    }
    None
}

impl AutomationsConfig {
    /// Validates and writes the config atomically.
    ///
    /// # Errors
    /// The config is invalid or the file cannot be written.
    pub fn save(&self, dir: &Path) -> Result<(), AutomationError> {
        self.validate()?;
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|_| AutomationError::ConfigUnwritable)?;
        std::fs::create_dir_all(dir).map_err(|_| AutomationError::ConfigUnwritable)?;
        let path = dir.join(CONFIG_FILE);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, bytes)
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|_| AutomationError::ConfigUnwritable)
    }

    /// # Errors
    /// No job with this id, or switching on a job that works the queue (#953).
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), AutomationError> {
        let job = self
            .jobs
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| unknown(id))?;
        if enabled && works_queue(&job.prompt) {
            return Err(AutomationError::WorksQueue { id: job.id.clone() });
        }
        job.enabled = enabled;
        Ok(())
    }

    /// # Errors
    /// No job with this id.
    pub fn remove(&mut self, id: &str) -> Result<(), AutomationError> {
        let before = self.jobs.len();
        self.jobs.retain(|j| j.id != id);
        if self.jobs.len() == before {
            return Err(unknown(id));
        }
        Ok(())
    }

    /// Applies an edit from the app: `original` names the job that is changed, `None` adds one.
    /// The app edits schedule, prompt, directory and the switch only: a changed job keeps its id
    /// and precheck from the file, and a new job may only use the built-in wake precheck.
    ///
    /// # Errors
    /// Unknown original, a changed id, a new job with another precheck, an enabled job that works
    /// the queue (#953), or an invalid result.
    pub fn apply_edit(
        &mut self,
        original: Option<&str>,
        mut job: JobConfig,
    ) -> Result<(), AutomationError> {
        job.id = job.id.trim().to_owned();
        if job.enabled && works_queue(&job.prompt) {
            return Err(AutomationError::WorksQueue { id: job.id.clone() });
        }
        match original {
            Some(id) => {
                let slot = self
                    .jobs
                    .iter_mut()
                    .find(|j| j.id == id)
                    .ok_or_else(|| unknown(id))?;
                if job.id != slot.id {
                    return Err(AutomationError::IdChanged);
                }
                job.precheck = slot.precheck.clone();
                *slot = job;
            }
            None => {
                if job.precheck != Precheck::WakeDigest {
                    return Err(AutomationError::PrecheckFixed);
                }
                self.jobs.push(job);
            }
        }
        self.validate()
    }
}

/// A job as the app sends it (JSON text); a malformed schedule or field is a refusal.
///
/// # Errors
/// The text is no valid job.
pub fn parse_job(text: &str) -> Result<JobConfig, AutomationError> {
    serde_json::from_str(text).map_err(|_| AutomationError::JobInvalid {
        schedule: schedule_problem(text),
    })
}

/// The schedule's own cause when a job text fails on it (a cron field or a time out of range),
/// so the app can name it; `None` when the schedule is not the problem.
fn schedule_problem(text: &str) -> Option<ScheduleError> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let schedule = value.get("schedule")?;
    let time = |key: &str, of: &serde_json::Value| {
        of.get(key)
            .and_then(serde_json::Value::as_str)
            .and_then(|s| TimeOfDay::try_from(s.to_owned()).err())
    };
    match schedule.get("kind")?.as_str()? {
        "cron" => CronExpr::parse(schedule.get("expr")?.as_str()?).err(),
        "daily" => time("at", schedule),
        "interval" => {
            let window = schedule.get("window")?;
            time("from", window).or_else(|| time("to", window))
        }
        _ => None,
    }
}

fn unknown(id: &str) -> AutomationError {
    AutomationError::Unknown { id: id.to_owned() }
}

#[cfg(test)]
mod tests {
    use time::macros::{datetime, offset};

    use super::super::schedule::{JobState, Schedule, TimeOfDay};
    use super::*;

    const OFF: UtcOffset = offset!(UTC);

    fn job(id: &str, enabled: bool) -> JobConfig {
        JobConfig {
            id: id.to_owned(),
            enabled,
            schedule: Schedule::Daily {
                at: TimeOfDay::new(8, 0).unwrap(),
            },
            precheck: Precheck::WakeDigest,
            prompt: "look".to_owned(),
            directory: "~/work".to_owned(),
        }
    }

    fn record(job: &str, at: i64, outcome: RunOutcome, notify: bool) -> RunRecord {
        RunRecord {
            job: job.to_owned(),
            at,
            outcome,
            excerpt: format!("run {at}"),
            notify,
        }
    }

    #[test]
    fn run_now_requests_round_trip_and_are_taken_once() {
        let dir = tempfile::tempdir().unwrap();
        assert!(take_run_now(dir.path()).is_empty());
        request_run_now(dir.path(), "night/run").unwrap();
        request_run_now(dir.path(), "night/run").unwrap();
        request_run_now(dir.path(), "tick").unwrap();
        std::fs::write(dir.path().join(RUN_NOW_DIR).join("not-hex"), b"").unwrap();
        assert_eq!(
            run_now_requested(dir.path()),
            BTreeSet::from(["night/run".to_owned(), "tick".to_owned()])
        );
        assert_eq!(take_run_now(dir.path()), vec!["night/run", "tick"]);
        assert!(take_run_now(dir.path()).is_empty());
        assert_eq!(
            std::fs::read_dir(dir.path().join(RUN_NOW_DIR))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn overview_maps_state_history_and_requests() {
        let now = datetime!(2026-11-12 10:00 UTC);
        let config = AutomationsConfig {
            jobs: vec![
                job("fresh", true),
                job("retry", true),
                job("off", false),
                job("healed", true),
            ],
        };
        let mut state = SchedulerState::default();
        state.jobs.insert(
            "retry".into(),
            JobState {
                last_run: Some(100),
                next_run: Some(900),
                retry_at: Some(500),
                attempts: 2,
                failure_reported: true,
                schedule: None,
            },
        );
        state.jobs.insert(
            "off".into(),
            JobState {
                next_run: Some(900),
                ..JobState::default()
            },
        );
        let log = RunLog {
            records: vec![
                record("retry", 50, RunOutcome::GaveUp, true),
                record("retry", 60, RunOutcome::Failed, false),
                record("healed", 10, RunOutcome::GaveUp, true),
                record("healed", 20, RunOutcome::NoHit, false),
                record("off", 30, RunOutcome::Succeeded, false),
            ],
            acks: std::collections::BTreeMap::new(),
        };
        let requested = BTreeSet::from(["fresh".to_owned()]);
        let views = overview(&config, &state, &log, &requested, now, OFF);
        let ids: Vec<_> = views.iter().map(|v| v.job.id.as_str()).collect();
        assert_eq!(ids, ["fresh", "retry", "off", "healed"]);

        let fresh = &views[0];
        assert_eq!(
            fresh.next_run,
            Some(datetime!(2026-11-13 08:00 UTC).unix_timestamp())
        );
        assert!(fresh.run_requested && !fresh.retrying && fresh.last.is_none());

        let retry = &views[1];
        assert_eq!(
            (retry.next_run, retry.retrying, retry.attempts),
            (Some(500), true, 2)
        );
        assert_eq!(retry.last_run, Some(100));
        assert_eq!(retry.last.as_ref().map(|r| r.at), Some(60));
        assert_eq!(retry.failure.as_ref().map(|r| r.at), Some(50));

        let off = &views[2];
        assert_eq!((off.next_run, off.last_run), (None, Some(30)));
        assert!(off.failure.is_none());

        assert!(
            views[3].failure.is_none(),
            "a later no-hit closes the streak"
        );
    }

    #[test]
    fn edits_keep_id_and_precheck_and_validate() {
        let mut config = AutomationsConfig {
            jobs: vec![JobConfig {
                precheck: Precheck::Shell {
                    command: "test -f x".into(),
                },
                ..job("shell", true)
            }],
        };
        let mut edit = job("shell", false);
        edit.prompt = "new prompt".into();
        config.apply_edit(Some("shell"), edit).unwrap();
        assert_eq!(config.jobs[0].prompt, "new prompt");
        assert!(!config.jobs[0].enabled);
        assert!(matches!(config.jobs[0].precheck, Precheck::Shell { .. }));

        assert!(
            config
                .apply_edit(Some("shell"), job("renamed", true))
                .is_err()
        );
        assert!(
            config
                .apply_edit(Some("missing"), job("missing", true))
                .is_err()
        );
        let event = JobConfig {
            precheck: Precheck::Shell {
                command: "true".into(),
            },
            ..job("new", true)
        };
        assert!(config.clone().apply_edit(None, event).is_err());
        assert!(
            config
                .clone()
                .apply_edit(None, job(" shell ", true))
                .is_err(),
            "duplicate id"
        );
        let empty = JobConfig {
            prompt: " ".into(),
            ..job("empty", true)
        };
        assert!(config.clone().apply_edit(None, empty).is_err());
        config.apply_edit(None, job(" tick ", true)).unwrap();
        assert_eq!(config.jobs[1].id, "tick");

        config.set_enabled("tick", false).unwrap();
        assert!(!config.jobs[1].enabled);
        assert!(config.set_enabled("nope", true).is_err());
        config.remove("tick").unwrap();
        assert!(config.remove("tick").is_err());
    }

    #[test]
    fn a_refused_job_text_names_its_schedule_cause() {
        let text = |schedule: &str| {
            format!(
                r#"{{"id":"tick","enabled":true,"schedule":{schedule},"precheck":{{"kind":"wake_digest"}},"prompt":"look","directory":"~"}}"#
            )
        };
        let cause = |schedule: &str| match parse_job(&text(schedule)) {
            Err(AutomationError::JobInvalid { schedule }) => schedule,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            cause(r#"{"kind":"cron","expr":"61 * * * *"}"#),
            Some(ScheduleError::CronNumber {
                value: "61".into(),
                min: 0,
                max: 59
            })
        );
        assert_eq!(
            cause(r#"{"kind":"daily","at":"8 Uhr"}"#),
            Some(ScheduleError::TimeFormat {
                got: "8 Uhr".into()
            })
        );
        assert_eq!(
            cause(
                r#"{"kind":"interval","every_minutes":5,"window":{"from":"22:00","to":"24:00"}}"#
            ),
            Some(ScheduleError::TimeOutOfRange {
                hour: 24,
                minute: 0
            })
        );
        assert_eq!(cause(r#"{"kind":"weekly"}"#), None);
        assert!(parse_job(&text(r#"{"kind":"daily","at":"08:00"}"#)).is_ok());
    }

    #[test]
    fn a_job_that_works_the_queue_is_never_switched_on_from_the_app() {
        let queue = JobConfig {
            prompt: "Run gitoodo next --worker w --host mac and do it.".into(),
            ..job("queue", false)
        };
        let mut config = AutomationsConfig {
            jobs: vec![queue.clone()],
        };
        let err = config.set_enabled("queue", true).unwrap_err();
        assert_eq!(err, AutomationError::WorksQueue { id: "queue".into() });
        assert!(err.to_string().contains("autopilot"), "{err}");
        assert!(!config.jobs[0].enabled);
        // Switched off it can be edited, and with a reporting prompt switched on again.
        config.apply_edit(Some("queue"), queue.clone()).unwrap();
        assert!(
            config
                .apply_edit(
                    Some("queue"),
                    JobConfig {
                        enabled: true,
                        ..queue.clone()
                    }
                )
                .is_err()
        );
        assert!(
            config
                .clone()
                .apply_edit(
                    None,
                    JobConfig {
                        id: "new".into(),
                        enabled: true,
                        ..queue
                    }
                )
                .is_err()
        );
        config
            .apply_edit(Some("queue"), job("queue", false))
            .unwrap();
        config.set_enabled("queue", true).unwrap();
        assert!(config.jobs[0].enabled);
    }

    #[test]
    fn the_view_marks_a_job_that_works_the_queue_as_replaced() {
        let config = AutomationsConfig {
            jobs: vec![
                JobConfig {
                    prompt: "Look at the Gitoodo queue and handle what is due now. Ask when you are blocked.".into(),
                    ..job("tick", false)
                },
                job("daily", true),
            ],
        };
        let views = overview(
            &config,
            &SchedulerState::default(),
            &RunLog::default(),
            &BTreeSet::new(),
            datetime!(2026-01-01 00:00 UTC),
            OFF,
        );
        let replaced: Vec<_> = views.iter().map(|v| v.replaced).collect();
        assert_eq!(replaced, [true, false]);
    }

    #[test]
    fn save_writes_a_config_that_loads_again() {
        let dir = tempfile::tempdir().unwrap();
        let config = AutomationsConfig {
            jobs: vec![job("tick", true)],
        };
        config.save(dir.path()).unwrap();
        assert_eq!(AutomationsConfig::load(dir.path()).unwrap(), config);
        let invalid = AutomationsConfig {
            jobs: vec![job("a", true), job("a", true)],
        };
        assert!(invalid.save(dir.path()).is_err());
        assert_eq!(AutomationsConfig::load(dir.path()).unwrap(), config);
    }

    #[test]
    fn overview_previews_edited_schedules_and_skips_out_of_window_overdue_slots() {
        use super::super::schedule::Window;
        let now = datetime!(2026-11-13 09:00 UTC);
        let night = Schedule::Interval {
            every_minutes: 60,
            window: Some(Window {
                from: TimeOfDay::new(22, 0).unwrap(),
                to: TimeOfDay::new(6, 0).unwrap(),
            }),
        };
        let edited = Schedule::Daily {
            at: TimeOfDay::new(11, 0).unwrap(),
        };
        let old = Schedule::Daily {
            at: TimeOfDay::new(23, 0).unwrap(),
        };
        let config = AutomationsConfig {
            jobs: vec![
                JobConfig {
                    schedule: edited.clone(),
                    ..job("edited", true)
                },
                JobConfig {
                    schedule: night.clone(),
                    ..job("windowed", true)
                },
                job("overdue-daily", true),
            ],
        };
        let mut state = SchedulerState::default();
        state.jobs.insert(
            "edited".into(),
            JobState {
                next_run: Some(datetime!(2026-11-13 23:00 UTC).unix_timestamp()),
                retry_at: Some(datetime!(2026-11-13 09:05 UTC).unix_timestamp()),
                attempts: 1,
                schedule: Some(old),
                ..JobState::default()
            },
        );
        state.jobs.insert(
            "windowed".into(),
            JobState {
                next_run: Some(datetime!(2026-11-12 22:00 UTC).unix_timestamp()),
                retry_at: Some(datetime!(2026-11-13 05:55 UTC).unix_timestamp()),
                attempts: 1,
                schedule: Some(night),
                ..JobState::default()
            },
        );
        state.jobs.insert(
            "overdue-daily".into(),
            JobState {
                next_run: Some(datetime!(2026-11-13 08:00 UTC).unix_timestamp()),
                schedule: Some(Schedule::Daily {
                    at: TimeOfDay::new(8, 0).unwrap(),
                }),
                ..JobState::default()
            },
        );
        let views = overview(
            &config,
            &state,
            &RunLog::default(),
            &BTreeSet::new(),
            now,
            OFF,
        );
        // Edited job immediately previews its new schedule instead of the stale state.
        assert_eq!(
            views[0].next_run,
            Some(datetime!(2026-11-13 11:00 UTC).unix_timestamp())
        );
        assert!(!views[0].retrying && views[0].attempts == 0);
        // Overdue windowed interval (including a pending retry) outside its window previews
        // tonight's window start and drops the stale retry badge.
        assert_eq!(
            views[1].next_run,
            Some(datetime!(2026-11-13 22:00 UTC).unix_timestamp())
        );
        assert!(!views[1].retrying && views[1].attempts == 0);
        // Overdue daily job stays at its missed slot so the UI shows it as catching up.
        assert_eq!(
            views[2].next_run,
            Some(datetime!(2026-11-13 08:00 UTC).unix_timestamp())
        );
    }
}
