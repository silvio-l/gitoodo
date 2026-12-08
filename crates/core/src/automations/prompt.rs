//! Prompt automations (#349): a schedule, a precheck and a prompt. The precheck is cheap and runs
//! without Claude; only a hit starts an interactive Claude Code session on the PTY host, so a
//! "no hit" consumes no usage.
//!
//! Everything here is pure or file based; starting the session, the usage gate and the host
//! limits live in the dispatcher (`crates/cli/src/dispatcher.rs`).
//!
//! Trust: jobs, shell commands and prompts come from the local file [`CONFIG_FILE`] in the config
//! folder, never from forge content. The shell precheck runs with a small allow-listed
//! environment, so no token of the service reaches it.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, UtcOffset};

use super::error::AutomationError;
use super::events::{DEFAULT_MAX_PER_HOUR, EventKind};
use super::schedule::{Job, Outcome, RetryPolicy, Schedule, SchedulerState};
use crate::queue::Picture;

/// Local job definitions inside [`crate::paths::config_dir`].
pub const CONFIG_FILE: &str = "automation-jobs.json";
/// Run history and wake acknowledgements inside [`crate::paths::state_dir`].
pub const RUNS_FILE: &str = "automation-runs.json";
/// Run records kept; older ones are dropped.
pub const MAX_RECORDS: usize = 200;
/// Longest log excerpt of a record, in characters.
pub const MAX_EXCERPT_CHARS: usize = 2000;
/// A shell precheck that runs longer is a failure.
pub const SHELL_TIMEOUT_SECS: u64 = 60;
/// Key prefix of automation sessions in the dispatcher (`GITOODO_ISSUE` of the session).
pub const SESSION_PREFIX: &str = "automation:";
/// Variables a shell precheck inherits; nothing else (no token of the service).
pub const SHELL_ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "LC_ALL",
    "TMPDIR",
    "SHELL",
    "SystemRoot",
    "COMSPEC",
];

/// What decides whether a session starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Precheck {
    /// Built in: the wake digest of the queue picture differs from the last handled one and has
    /// waking lines (the same rule as `gitoodo status --changed`).
    WakeDigest,
    /// A shell command from the local config: exit 0 is a hit, exit 1 no hit, anything else (or
    /// a timeout) a failed check.
    Shell { command: String },
    /// Event trigger (#350): a hit when the repository got a new issue, comment or open/closed
    /// change from a trusted author since the last poll; the job's schedule is the poll interval.
    Event {
        /// Id of the connected account whose token polls the forge.
        account: String,
        /// `owner/name`.
        repo: String,
        events: Vec<EventKind>,
        /// Sessions this automation may start per hour; further events wait.
        #[serde(default = "default_max_per_hour")]
        max_per_hour: u32,
    },
    /// Built in (#2074): the memory changed since the last optimisation run, the worker rule texts
    /// are new, or a person asked for a run (`crate::memory::optimize`).
    MemoryOptimization,
    /// Built in (#2241): a repository is due for its context optimisation (notes wait or its
    /// context files grew clearly, at most weekly, none while its context pull request is open;
    /// `crate::repo_context`).
    ContextOptimization,
    /// Built in (#2558): a warning or error signature in the logs of this machine or its
    /// satellites is new or grew clearly since its last verdict (`crate::log_audit`).
    LogAudit,
}

const fn default_max_per_hour() -> u32 {
    DEFAULT_MAX_PER_HOUR
}

fn yes() -> bool {
    true
}

/// One job as written in [`CONFIG_FILE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobConfig {
    pub id: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub schedule: Schedule,
    pub precheck: Precheck,
    /// What the session is told; typed as the first message of the interactive session.
    pub prompt: String,
    /// Working folder of the session (`~/` is expanded).
    pub directory: String,
}

/// The local automation config.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationsConfig {
    #[serde(default)]
    pub jobs: Vec<JobConfig>,
}

impl AutomationsConfig {
    /// Missing file means no jobs; an unreadable or invalid file fails closed.
    ///
    /// # Errors
    /// The file exists but cannot be read, parsed or validated.
    pub fn load(dir: &Path) -> Result<Self, AutomationError> {
        let config: Self = match std::fs::read(dir.join(CONFIG_FILE)) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|_| AutomationError::ConfigInvalid)?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(_) => return Err(AutomationError::ConfigUnreadable),
        };
        config.validate()?;
        Ok(config)
    }

    /// # Errors
    /// Empty or duplicate id, interval of zero, empty prompt, directory or shell command.
    pub fn validate(&self) -> Result<(), AutomationError> {
        let mut seen = std::collections::BTreeSet::new();
        for job in &self.jobs {
            let id = job.id.trim();
            if id.is_empty() || !seen.insert(id) {
                return Err(AutomationError::IdsNotUnique);
            }
            job.schedule
                .validate()
                .map_err(|schedule| AutomationError::Schedule {
                    id: id.to_owned(),
                    schedule,
                })?;
            if job.prompt.trim().is_empty() || job.directory.trim().is_empty() {
                return Err(AutomationError::Required { id: id.to_owned() });
            }
            if matches!(&job.precheck, Precheck::Shell { command } if command.trim().is_empty()) {
                return Err(AutomationError::ShellEmpty { id: id.to_owned() });
            }
            if let Precheck::Event {
                account,
                repo,
                events,
                max_per_hour,
            } = &job.precheck
                && (account.trim().is_empty()
                    || repo.trim().is_empty()
                    || events.is_empty()
                    || *max_per_hour == 0)
            {
                return Err(AutomationError::EventIncomplete { id: id.to_owned() });
            }
        }
        Ok(())
    }

    /// The enabled jobs as the scheduler sees them.
    #[must_use]
    pub fn scheduled(&self) -> Vec<Job> {
        self.jobs
            .iter()
            .filter(|j| j.enabled)
            .map(|j| Job {
                id: j.id.clone(),
                schedule: j.schedule.clone(),
            })
            .collect()
    }

    #[must_use]
    pub fn find(&self, id: &str) -> Option<&JobConfig> {
        self.jobs.iter().find(|j| j.id == id)
    }
}

/// Result of a precheck.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    Hit,
    NoHit,
    /// The check itself failed; counts as a failed run (retry with backoff).
    Failed(String),
}

/// Reads the exit of a shell precheck: 0 hit, 1 no hit, anything else (or none: killed, timeout)
/// a failed check.
#[must_use]
pub fn interpret_exit(code: Option<i32>) -> CheckResult {
    match code {
        Some(0) => CheckResult::Hit,
        Some(1) => CheckResult::NoHit,
        Some(other) => CheckResult::Failed(format!("precheck exited with {other}")),
        None => CheckResult::Failed("precheck was stopped (timeout or signal)".to_owned()),
    }
}

/// The built-in wake precheck: a hit when the picture has waking lines and its digest differs
/// from `ack` (or an unsorted issue is open). Returns the digest to acknowledge after a
/// successful session.
#[must_use]
pub fn wake_check(picture: &Picture, ack: Option<&str>) -> (CheckResult, String) {
    let digest = picture.wake_digest();
    let hit = picture.waking().next().is_some() && picture.changed_since(ack);
    (
        if hit {
            CheckResult::Hit
        } else {
            CheckResult::NoHit
        },
        digest,
    )
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    /// The precheck did not hit: no session, no usage.
    NoHit,
    /// The session ran and finished.
    Succeeded,
    /// The session or the check failed; a retry or the next slot follows.
    Failed,
    /// Failed for good (retries used up); the user is to be told.
    GaveUp,
}

/// One entry of the run history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    pub job: String,
    /// Unix seconds when the run was settled.
    pub at: i64,
    pub outcome: RunOutcome,
    /// Last output of the check or the session, cleaned and bounded.
    pub excerpt: String,
    /// Set when this record is the one report of a failure streak.
    pub notify: bool,
}

/// Run history plus the wake digest each job last handled; persisted as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunLog {
    pub records: Vec<RunRecord>,
    #[serde(default)]
    pub acks: BTreeMap<String, String>,
}

impl RunLog {
    /// A missing or unreadable file starts empty (volatile data).
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(io::Error::other)?,
        )?;
        std::fs::rename(&tmp, path)
    }

    fn push(&mut self, record: RunRecord) {
        self.records.push(record);
        let over = self.records.len().saturating_sub(MAX_RECORDS);
        self.records.drain(..over);
    }

    /// The newest `limit` records of `job` (all jobs when `None`), newest first.
    #[must_use]
    pub fn recent(&self, job: Option<&str>, limit: usize) -> Vec<&RunRecord> {
        self.records
            .iter()
            .rev()
            .filter(|r| job.is_none_or(|j| r.job == j))
            .take(limit)
            .collect()
    }
}

/// What a finished run turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finished {
    NoHit,
    /// The session ended; `ok` when it finished its turn. `ack` is the wake digest it handled.
    Session {
        ok: bool,
        ack: Option<String>,
    },
    CheckFailed,
}

/// Result of [`settle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settled {
    pub outcome: Outcome,
    /// The user is to be told (first give-up of a failure streak).
    pub notify: bool,
}

/// Records a finished run in the scheduler state and the history. A failure retries with
/// backoff; after the last retry it is reported once per failure streak (`Settled::notify`).
#[expect(
    clippy::too_many_arguments,
    reason = "one settle step takes the persisted state, the log and the finished run"
)]
pub fn settle(
    state: &mut SchedulerState,
    log: &mut RunLog,
    job: &Job,
    now: OffsetDateTime,
    offset: UtcOffset,
    policy: RetryPolicy,
    finished: Finished,
    excerpt: &str,
) -> Settled {
    let ok = matches!(
        finished,
        Finished::NoHit | Finished::Session { ok: true, .. }
    );
    let outcome = state.record_result(job, now, offset, ok, policy);
    let notify = matches!(outcome, Outcome::GaveUp { report: true });
    let run_outcome = match (&finished, outcome) {
        (Finished::NoHit, _) => RunOutcome::NoHit,
        (_, Outcome::Succeeded) => RunOutcome::Succeeded,
        (_, Outcome::Retry { .. }) => RunOutcome::Failed,
        (_, Outcome::GaveUp { .. }) => RunOutcome::GaveUp,
    };
    if let Finished::Session {
        ok: true,
        ack: Some(digest),
    } = finished
    {
        log.acks.insert(job.id.clone(), digest);
    }
    log.push(RunRecord {
        job: job.id.clone(),
        at: now.unix_timestamp(),
        outcome: run_outcome,
        excerpt: clean_excerpt(excerpt.as_bytes()),
        notify,
    });
    Settled { outcome, notify }
}

/// Last [`MAX_EXCERPT_CHARS`] characters of terminal or command output without escape sequences
/// and control characters (newlines stay), trimmed.
#[must_use]
pub fn clean_excerpt(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(text.len().min(MAX_EXCERPT_CHARS * 2));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: parameters up to a final byte in 0x40..=0x7e.
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ST.
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' {
                            break;
                        }
                        if n == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' | '\t' => out.push(c),
            '\r' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let trimmed = out.trim();
    let count = trimmed.chars().count();
    trimmed
        .chars()
        .skip(count.saturating_sub(MAX_EXCERPT_CHARS))
        .collect()
}

#[cfg(test)]
mod tests {
    use time::macros::{datetime, offset};

    use super::super::schedule::{TimeOfDay, Window};
    use super::*;
    use crate::queue::{Row, RowKind, Summary};

    const OFF: UtcOffset = offset!(UTC);

    fn job() -> Job {
        Job {
            id: "digest".to_owned(),
            schedule: Schedule::Interval {
                every_minutes: 30,
                window: None::<Window>,
            },
        }
    }

    fn row(line: &str, automated: bool) -> Row {
        Row {
            repo: "r".into(),
            kind: RowKind::Issue,
            number: 1,
            title: "t".into(),
            html_url: String::new(),
            status: "-".into(),
            labels: vec![],
            extras: vec![],
            age: "<1h".into(),
            warning: false,
            automated,
            line: line.to_owned(),
        }
    }

    fn picture(rows: Vec<Row>) -> Picture {
        Picture {
            rows,
            summary: Summary {
                issues: 0,
                prs: 0,
                human: 0,
                warnings: 0,
                repos: 1,
                not_read: 0,
            },
        }
    }

    #[test]
    fn exit_codes_decide_the_check() {
        let cases = [
            (Some(0), CheckResult::Hit),
            (Some(1), CheckResult::NoHit),
            (
                Some(2),
                CheckResult::Failed("precheck exited with 2".into()),
            ),
            (
                None,
                CheckResult::Failed("precheck was stopped (timeout or signal)".into()),
            ),
        ];
        for (code, want) in cases {
            assert_eq!(interpret_exit(code), want, "{code:?}");
        }
    }

    #[test]
    fn wake_check_hits_only_on_a_changed_waking_picture() {
        let waking = picture(vec![row("a", false)]);
        let digest = waking.wake_digest();
        let automated = picture(vec![row("a", true)]);
        let cases = [
            ("first time, waking lines", &waking, None, true),
            (
                "unchanged since the ack",
                &waking,
                Some(digest.as_str()),
                false,
            ),
            ("changed since the ack", &waking, Some("old"), true),
            ("empty picture", &picture(vec![]), None, false),
            ("only automated lines", &automated, None, false),
        ];
        for (name, p, ack, hit) in cases {
            let (result, got) = wake_check(p, ack);
            assert_eq!(result == CheckResult::Hit, hit, "{name}");
            assert_eq!(got, p.wake_digest(), "{name}");
        }
    }

    #[test]
    fn config_rules_table() {
        let base = JobConfig {
            id: "a".into(),
            enabled: true,
            schedule: Schedule::Daily {
                at: TimeOfDay::new(8, 0).unwrap(),
            },
            precheck: Precheck::WakeDigest,
            prompt: "go".into(),
            directory: "~/x".into(),
        };
        let with = |f: fn(&mut JobConfig)| {
            let mut j = base.clone();
            f(&mut j);
            j
        };
        let cases: Vec<(&str, Vec<JobConfig>, bool)> = vec![
            ("valid", vec![base.clone()], true),
            ("duplicate id", vec![base.clone(), base.clone()], false),
            ("empty id", vec![with(|j| j.id = " ".into())], false),
            (
                "empty prompt",
                vec![with(|j| j.prompt = String::new())],
                false,
            ),
            (
                "empty directory",
                vec![with(|j| j.directory = String::new())],
                false,
            ),
            (
                "empty shell",
                vec![with(|j| {
                    j.precheck = Precheck::Shell {
                        command: " ".into(),
                    }
                })],
                false,
            ),
            (
                "zero interval",
                vec![with(|j| {
                    j.schedule = Schedule::Interval {
                        every_minutes: 0,
                        window: None,
                    }
                })],
                false,
            ),
        ];
        for (name, jobs, ok) in cases {
            assert_eq!(AutomationsConfig { jobs }.validate().is_ok(), ok, "{name}");
        }
        let mut disabled = base;
        disabled.enabled = false;
        assert!(
            AutomationsConfig {
                jobs: vec![disabled]
            }
            .scheduled()
            .is_empty()
        );
    }

    #[test]
    fn event_trigger_config_is_validated() {
        let job = |precheck| JobConfig {
            id: "e".into(),
            enabled: true,
            schedule: Schedule::Interval {
                every_minutes: 1,
                window: None,
            },
            precheck,
            prompt: "go".into(),
            directory: "~".into(),
        };
        let event = |account: &str, events: Vec<EventKind>, max_per_hour| Precheck::Event {
            account: account.into(),
            repo: "o/r".into(),
            events,
            max_per_hour,
        };
        let cases = [
            (event("a", vec![EventKind::IssueOpened], 6), true),
            (event("", vec![EventKind::IssueOpened], 6), false),
            (event("a", vec![], 6), false),
            (event("a", vec![EventKind::CommentCreated], 0), false),
        ];
        for (precheck, ok) in cases {
            let config = AutomationsConfig {
                jobs: vec![job(precheck)],
            };
            assert_eq!(config.validate().is_ok(), ok);
        }
        let json = r#"{"jobs":[{"id":"e","schedule":{"kind":"interval","every_minutes":1},
            "precheck":{"kind":"event","account":"a","repo":"o/r","events":["issue_opened","status_changed"]},
            "prompt":"p","directory":"~"}]}"#;
        let parsed: AutomationsConfig = serde_json::from_str(json).unwrap();
        assert!(matches!(
            &parsed.jobs[0].precheck,
            Precheck::Event {
                max_per_hour: 6,
                ..
            }
        ));
    }

    #[test]
    fn config_file_is_parsed_and_unknown_fields_fail_closed() {
        let dir = tempdir();
        assert!(AutomationsConfig::load(&dir).unwrap().jobs.is_empty());
        let json = r#"{"jobs":[{"id":"w","schedule":{"kind":"daily","at":"08:30"},
            "precheck":{"kind":"shell","command":"test -f /x"},"prompt":"p","directory":"~"}]}"#;
        std::fs::write(dir.join(CONFIG_FILE), json).unwrap();
        let config = AutomationsConfig::load(&dir).unwrap();
        assert!(config.jobs[0].enabled);
        assert_eq!(
            config.jobs[0].precheck,
            Precheck::Shell {
                command: "test -f /x".into()
            }
        );
        std::fs::write(dir.join(CONFIG_FILE), r#"{"jobs":[],"extra":1}"#).unwrap();
        assert!(AutomationsConfig::load(&dir).is_err());
    }

    fn tempdir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gitoodo-prompt-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn no_hit_is_recorded_without_a_failure() {
        let mut state = SchedulerState::default();
        let mut log = RunLog::default();
        let now = datetime!(2026-11-12 10:00 UTC);
        let s = settle(
            &mut state,
            &mut log,
            &job(),
            now,
            OFF,
            RetryPolicy::default(),
            Finished::NoHit,
            "",
        );
        assert_eq!(s.outcome, Outcome::Succeeded);
        assert!(!s.notify);
        assert_eq!(log.records[0].outcome, RunOutcome::NoHit);
        assert_eq!(state.jobs["digest"].attempts, 0);
    }

    #[test]
    fn failing_session_retries_then_notifies_once() {
        let mut state = SchedulerState::default();
        let mut log = RunLog::default();
        let policy = RetryPolicy::default();
        let mut now = datetime!(2026-11-12 10:00 UTC);
        let mut steps = Vec::new();
        for _ in 0..4 {
            let s = settle(
                &mut state,
                &mut log,
                &job(),
                now,
                OFF,
                policy,
                Finished::Session {
                    ok: false,
                    ack: Some("d".into()),
                },
                "\u{1b}[31mboom\u{1b}[0m",
            );
            steps.push((log.records.last().unwrap().outcome, s.notify));
            now += time::Duration::hours(1);
        }
        assert_eq!(
            steps,
            vec![
                (RunOutcome::Failed, false),
                (RunOutcome::Failed, false),
                (RunOutcome::Failed, false),
                (RunOutcome::GaveUp, true),
            ]
        );
        assert_eq!(log.records[0].excerpt, "boom");
        assert!(log.acks.is_empty(), "a failed session acknowledges nothing");
        // The next streak of failures is not reported again until a success.
        for _ in 0..4 {
            settle(
                &mut state,
                &mut log,
                &job(),
                now,
                OFF,
                policy,
                Finished::CheckFailed,
                "",
            );
            now += time::Duration::hours(1);
        }
        assert!(!log.records.last().unwrap().notify);
    }

    #[test]
    fn successful_session_acknowledges_the_digest() {
        let mut state = SchedulerState::default();
        let mut log = RunLog::default();
        let s = settle(
            &mut state,
            &mut log,
            &job(),
            datetime!(2026-11-12 10:00 UTC),
            OFF,
            RetryPolicy::default(),
            Finished::Session {
                ok: true,
                ack: Some("d1".into()),
            },
            "done",
        );
        assert_eq!(s.outcome, Outcome::Succeeded);
        assert_eq!(log.acks["digest"], "d1");
        assert_eq!(log.records[0].outcome, RunOutcome::Succeeded);
    }

    #[test]
    fn history_is_bounded_and_filterable() {
        let mut log = RunLog::default();
        for i in 0..(MAX_RECORDS + 5) {
            log.push(RunRecord {
                job: if i % 2 == 0 { "a" } else { "b" }.into(),
                at: i64::try_from(i).unwrap(),
                outcome: RunOutcome::NoHit,
                excerpt: String::new(),
                notify: false,
            });
        }
        assert_eq!(log.records.len(), MAX_RECORDS);
        assert_eq!(log.records[0].at, 5);
        let recent = log.recent(Some("a"), 2);
        assert_eq!(recent.len(), 2);
        assert!(recent[0].at > recent[1].at && recent.iter().all(|r| r.job == "a"));
    }

    #[test]
    fn excerpt_strips_escapes_and_keeps_the_tail() {
        let long = "x".repeat(MAX_EXCERPT_CHARS + 50);
        let raw = format!("\u{1b}]0;title\u{7}\u{1b}[1;32mok\u{1b}[0m\r\n{long}");
        let out = clean_excerpt(raw.as_bytes());
        assert_eq!(out.chars().count(), MAX_EXCERPT_CHARS);
        assert!(out.chars().all(|c| c == 'x'));
        assert_eq!(clean_excerpt(b"\x1b[2Jhello\r\nworld\x07"), "hello\nworld");
    }

    #[test]
    fn run_log_round_trips_and_a_broken_file_starts_empty() {
        let dir = tempdir();
        let path = dir.join(RUNS_FILE);
        let mut log = RunLog::default();
        log.acks.insert("a".into(), "d".into());
        log.save(&path).unwrap();
        assert_eq!(RunLog::load(&path), log);
        std::fs::write(&path, "{").unwrap();
        assert_eq!(RunLog::load(&path), RunLog::default());
    }
}
