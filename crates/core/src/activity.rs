//! Activity records of the background services (#519): what the classifier and the dispatcher
//! did, not only what failed, in a form the app reads to show each component's health.
//!
//! One JSON object per line in `<state dir>/activity/<component>.jsonl`. Every text passes
//! through the log redaction ([`crate::logging::redact::clean_field`]) on the way to the file, so
//! a token can never reach a record, whatever the caller put into it. The file is capped; the
//! oldest lines go first.

use crate::logging::redact::clean_field;
use crate::queue::{Picture, RowKind};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// Format version of a record; readers skip records of another version.
pub const FORMAT: u32 = 1;
/// Once the file grows past this size, only its newest half is kept.
const MAX_BYTES: u64 = 256 * 1024;
/// Most label changes one poll record carries.
const MAX_LABELS: usize = 20;

/// The service that wrote a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    Classifier,
    Dispatcher,
}

impl Component {
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Classifier => "classifier.jsonl",
            Self::Dispatcher => "dispatcher.jsonl",
        }
    }
}

/// Why something failed, as far as the app can offer a fix for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The keychain wants the user's approval before a background read.
    KeychainApproval,
    /// No token is stored for the account.
    TokenMissing,
    /// The coding agent (Claude Code, Codex, ...) is not logged in or its login expired.
    AgentLogin,
    /// The coding agent is not installed.
    AgentMissing,
    /// The forge or another host could not be reached.
    Network,
    /// The forge answered with a server error (5xx); it is the forge's problem and retried (#872).
    ForgeServer,
    /// The main host could not push a worker machine's branch (#1491); the worker delivers
    /// again by itself.
    Delivery,
    Other,
}

/// Maps an error text to its [`Cause`]. The texts come from our own error types
/// (`SecretError`, the agent detection, the forge client), so the match is on their wording.
#[must_use]
pub fn cause_of(text: &str) -> Cause {
    let t = text.to_ascii_lowercase();
    let has = |parts: &[&str]| parts.iter().any(|p| t.contains(p));
    if has(&["keychain access", "needs approval", "keychain error"]) {
        Cause::KeychainApproval
    } else if has(&["no token"]) {
        Cause::TokenMissing
    } else if has(&[
        "not logged in",
        "logged out",
        "login expired",
        "sign in",
        "/login",
        "no usable claude login",
        "token expired",
    ]) {
        Cause::AgentLogin
    } else if has(&[
        "sign-in helper",
        "cannot exec",
        // git on a worker machine: its copy or worktree (#965), never a missing agent.
        "checkout:",
        "worktree:",
        "cannot change to",
    ]) {
        // git failing to start Gitoodo's own helper is no missing coding agent.
        Cause::Other
    } else if has(&["not installed", "no such file", "command not found"]) {
        Cause::AgentMissing
    } else if has(&["server error"]) {
        Cause::ForgeServer
    } else if has(&[
        "timed out",
        "timeout",
        "connection",
        "dns",
        "unreachable",
        "network",
    ]) {
        Cause::Network
    } else {
        Cause::Other
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// The service started.
    Started,
    /// The classifier finished a poll.
    Poll {
        repos: usize,
        classified: usize,
        unclassified: usize,
        /// Label changes of this poll (`owner/repo#n: …`), newest poll only.
        labels_set: Vec<String>,
        /// Notes of the orchestration rules (questions still pending, an allocation skipped,
        /// ...). Never mixed into `labels_set`, which the app lists as label changes (#337).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<String>,
    },
    /// The dispatcher started a worker.
    WorkerStarted { issue: String, worker: String },
    /// The dispatcher did not start a worker, or could not push a worker machine's branch.
    StartRefused {
        issue: Option<String>,
        reason: String,
        cause: Cause,
        /// The worker machine it concerns (a delivery, #1491); absent for this computer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
    /// The main host pushed a worker machine's branch (#1491): a delivery failure before it no
    /// longer holds.
    Delivered { issue: String, host: String },
    /// Something else failed (an account the classifier could not read, ...).
    Error {
        account: Option<String>,
        message: String,
        cause: Cause,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub v: u32,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub component: Component,
    /// Version of the service that wrote the record.
    pub version: String,
    #[serde(flatten)]
    pub event: Event,
}

impl Record {
    #[must_use]
    pub fn new(component: Component, event: Event) -> Self {
        Self {
            v: FORMAT,
            at: OffsetDateTime::now_utc(),
            component,
            version: crate::version().to_owned(),
            event,
        }
    }

    /// A refused start; the cause is derived from the reason.
    #[must_use]
    pub fn refused(issue: Option<&str>, reason: &str) -> Self {
        Self::new(
            Component::Dispatcher,
            Event::StartRefused {
                issue: issue.map(str::to_owned),
                cause: cause_of(reason),
                reason: reason.to_owned(),
                host: None,
            },
        )
    }

    /// The main host could not push the branch `host` delivered for `issue` (#1491). Its own
    /// cause, never guessed from the text: a timeout there is no unreachable server.
    #[must_use]
    pub fn delivery_failed(issue: &str, host: &str, reason: &str) -> Self {
        Self::new(
            Component::Dispatcher,
            Event::StartRefused {
                issue: Some(issue.to_owned()),
                cause: Cause::Delivery,
                reason: reason.to_owned(),
                host: Some(host.to_owned()),
            },
        )
    }

    /// The main host pushed the branch `host` delivered for `issue` (#1491).
    #[must_use]
    pub fn delivered(issue: &str, host: &str) -> Self {
        Self::new(
            Component::Dispatcher,
            Event::Delivered {
                issue: issue.to_owned(),
                host: host.to_owned(),
            },
        )
    }

    /// A failure of `component`; the cause is derived from the message.
    #[must_use]
    pub fn error(component: Component, account: Option<&str>, message: &str) -> Self {
        Self::new(
            component,
            Event::Error {
                account: account.map(str::to_owned),
                cause: cause_of(message),
                message: message.to_owned(),
            },
        )
    }

    /// The record as written: every text redacted, control characters escaped, length capped.
    #[must_use]
    pub fn cleaned(mut self) -> Self {
        let clean = |s: &mut String| *s = clean_field(s);
        clean(&mut self.version);
        match &mut self.event {
            Event::Started => {}
            Event::Poll {
                labels_set, notes, ..
            } => {
                labels_set.truncate(MAX_LABELS);
                labels_set.iter_mut().for_each(clean);
                notes.truncate(MAX_LABELS);
                notes.iter_mut().for_each(clean);
            }
            Event::WorkerStarted { issue, worker } => {
                clean(issue);
                clean(worker);
            }
            Event::StartRefused {
                issue,
                reason,
                host,
                ..
            } => {
                issue.iter_mut().for_each(clean);
                host.iter_mut().for_each(clean);
                clean(reason);
            }
            Event::Delivered { issue, host } => {
                clean(issue);
                clean(host);
            }
            Event::Error {
                account, message, ..
            } => {
                account.iter_mut().for_each(clean);
                clean(message);
            }
        }
        self
    }

    /// One line of the activity file, cleaned.
    ///
    /// # Errors
    /// Serialisation failure (not expected for these types).
    pub fn to_line(&self) -> serde_json::Result<String> {
        let mut line = serde_json::to_string(&self.clone().cleaned())?;
        line.push('\n');
        Ok(line)
    }
}

/// Poll numbers from the classifier's picture: repos, issues the classifier has sorted (a status,
/// or waiting for a human, stalled, held; #735) and issues still waiting for the intake.
/// `labels_set` carries label changes only; the rules' notes go to `notes`.
#[must_use]
pub fn poll_event(picture: &Picture, labels_set: Vec<String>, notes: Vec<String>) -> Event {
    let issues = picture.rows.iter().filter(|r| r.kind == RowKind::Issue);
    let (classified, unclassified) = issues.fold((0, 0), |(c, u), row| {
        let sorted = row.status != "-"
            || row.labels.iter().any(|l| {
                use crate::orchestration::catalog;
                catalog::is_sorted(catalog::alias(l))
            });
        if sorted { (c + 1, u) } else { (c, u + 1) }
    });
    Event::Poll {
        repos: picture.summary.repos,
        classified,
        unclassified,
        labels_set,
        notes,
    }
}

/// `<state dir>/activity/<component>.jsonl`.
#[must_use]
pub fn path_in(state_dir: &Path, component: Component) -> PathBuf {
    state_dir.join("activity").join(component.file_name())
}

/// Appends `record` (cleaned) to `path` and trims the file when it grew too large.
///
/// # Errors
/// The folder or file cannot be written.
pub fn append(path: &Path, record: &Record) -> std::io::Result<()> {
    let line = record.to_line().map_err(std::io::Error::other)?;
    // Same locked append-and-trim as the forge-write log: safe even with two writers.
    crate::forge_log::append_line(path, line.trim_end_matches('\n'), MAX_BYTES)
}

/// Appends `record` to its component's file under `state_dir`; a failure is only reported on
/// stderr, since activity must never stop a service.
pub fn record_in(state_dir: &Path, record: &Record) {
    if let Err(err) = append(&path_in(state_dir, record.component), record) {
        tracing::warn!(event = "activity.not_written", error = %err, "activity record not written");
    }
}

/// The last `max` readable records of `path`, oldest first. A missing file is no activity;
/// unreadable lines and records of another format version are skipped.
#[must_use]
pub fn read_recent(path: &Path, max: usize) -> Vec<Record> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let records: Vec<Record> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Record>(line).ok())
        .filter(|r| r.v == FORMAT)
        .collect();
    let skip = records.len().saturating_sub(max);
    records.into_iter().skip(skip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::redact::register_secret;

    #[test]
    fn records_never_contain_a_token() {
        let registered = "s3cr3t-registered-value-0123456789";
        register_secret(registered);
        let pattern = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path(), Component::Dispatcher);
        let texts = [
            format!("push failed: {registered}"),
            format!("Authorization: Bearer {pattern}"),
            format!("remote https://x:{pattern}@forge/repo"),
        ];
        for text in &texts {
            append(&path, &Record::refused(Some(text), text)).unwrap();
            append(
                &path,
                &Record::error(Component::Classifier, Some(text), text),
            )
            .unwrap();
            append(
                &path,
                &Record::new(
                    Component::Dispatcher,
                    Event::WorkerStarted {
                        issue: text.clone(),
                        worker: text.clone(),
                    },
                ),
            )
            .unwrap();
            append(
                &path,
                &Record::new(
                    Component::Classifier,
                    Event::Poll {
                        repos: 1,
                        classified: 0,
                        unclassified: 0,
                        labels_set: vec![text.clone()],
                        notes: vec![text.clone()],
                    },
                ),
            )
            .unwrap();
        }
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains(registered));
        assert!(!written.contains(pattern));
        assert_eq!(read_recent(&path, 100).len(), texts.len() * 4);
    }

    #[test]
    fn format_is_one_tagged_json_object_per_line() {
        let record = Record::refused(Some("a/o/r#4"), "claude is installed but not logged in");
        let line = record.to_line().unwrap();
        assert!(line.ends_with('\n') && !line.trim_end().contains('\n'));
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["v"], 1);
        assert_eq!(value["component"], "dispatcher");
        assert_eq!(value["event"], "start_refused");
        assert_eq!(value["issue"], "a/o/r#4");
        assert_eq!(value["cause"], "agent_login");
        assert!(value["at"].as_str().unwrap().ends_with('Z'));
    }

    #[test]
    fn reader_keeps_the_newest_valid_records() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path(), Component::Classifier);
        assert!(read_recent(&path, 5).is_empty());
        for n in 0..5 {
            append(
                &path,
                &Record::error(Component::Classifier, None, &format!("e{n}")),
            )
            .unwrap();
        }
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        writeln!(file, "not json").unwrap();
        writeln!(file, r#"{{"v":99,"event":"started"}}"#).unwrap();
        let recent = read_recent(&path, 2);
        let messages: Vec<_> = recent
            .iter()
            .map(|r| match &r.event {
                Event::Error { message, .. } => message.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(messages, ["e3", "e4"]);
    }

    #[test]
    fn file_is_trimmed_to_the_newest_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path(), Component::Dispatcher);
        let long = "x".repeat(900);
        for _ in 0..400 {
            append(&path, &Record::refused(None, &long)).unwrap();
        }
        assert!(std::fs::metadata(&path).unwrap().len() <= MAX_BYTES + 2048);
        let kept = read_recent(&path, usize::MAX);
        assert!(!kept.is_empty() && kept.len() < 400);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().lines().count(),
            kept.len()
        );
    }

    #[test]
    fn a_delivery_has_its_own_cause_and_a_success_record() {
        // "timed out" read as an unreachable server before (#1491).
        let failed = Record::delivery_failed(
            "a/o/r#4",
            "worker-mac",
            "the main host timed out pushing the branch",
        );
        let value: serde_json::Value = serde_json::from_str(&failed.to_line().unwrap()).unwrap();
        assert_eq!(value["event"], "start_refused");
        assert_eq!(value["cause"], "delivery");
        assert_eq!(value["host"], "worker-mac");
        let line = Record::delivered("a/o/r#4", "worker-mac")
            .to_line()
            .unwrap();
        let done: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(done["event"], "delivered");
        assert_eq!(done["issue"], "a/o/r#4");
        // A refused start of an older service, without a host, still reads.
        let old = r#"{"v":1,"at":"2026-11-20T08:45:28Z","component":"dispatcher","version":"1","event":"start_refused","issue":null,"reason":"x","cause":"network"}"#;
        assert!(serde_json::from_str::<Record>(old).is_ok());
    }

    #[test]
    fn causes_follow_our_error_wording() {
        let cases = [
            ("keychain access needs approval", Cause::KeychainApproval),
            ("keychain access was denied", Cause::KeychainApproval),
            (
                "no token (keychain or GITOODO_TOKEN_A)",
                Cause::TokenMissing,
            ),
            (
                "Claude Code is installed but not logged in. Run `claude` in a terminal and sign in.",
                Cause::AgentLogin,
            ),
            ("no usable Claude login: token expired", Cause::AgentLogin),
            ("codex is not installed", Cause::AgentMissing),
            (
                "git could not start the Gitoodo sign-in helper; reinstall or update Gitoodo. git \
                 said: fatal: cannot exec '/x/gitoodo': No such file or directory",
                Cause::Other,
            ),
            ("error sending request: connection refused", Cause::Network),
            ("server error (500)", Cause::ForgeServer),
            ("merge conflict", Cause::Other),
        ];
        for (text, cause) in cases {
            assert_eq!(cause_of(text), cause, "{text}");
        }
    }

    #[test]
    fn issues_waiting_for_a_human_stalled_or_held_count_as_classified() {
        let row = |labels: &[&str]| crate::queue::Row {
            repo: "r".into(),
            kind: RowKind::Issue,
            number: 1,
            title: String::new(),
            html_url: String::new(),
            status: "-".into(),
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            extras: Vec::new(),
            age: String::new(),
            warning: false,
            automated: false,
            line: String::new(),
        };
        let picture = Picture {
            rows: vec![
                row(&["gitoodo", "needs-human"]),
                row(&["stalled"]),
                row(&["extern", "priority:p2"]),
                row(&["needs-clarification"]),
                row(&["gitoodo", "priority:p1"]),
            ],
            summary: crate::queue::Summary {
                issues: 5,
                prs: 0,
                human: 1,
                warnings: 0,
                repos: 1,
                not_read: 0,
            },
        };
        let Event::Poll {
            classified,
            unclassified,
            ..
        } = poll_event(&picture, Vec::new(), Vec::new())
        else {
            panic!("not a poll");
        };
        assert_eq!((classified, unclassified), (4, 1));
    }

    #[test]
    fn poll_numbers_split_issues_by_status_label() {
        let row = |kind, status: &str| crate::queue::Row {
            repo: "r".into(),
            kind,
            number: 1,
            title: String::new(),
            html_url: String::new(),
            status: status.into(),
            labels: Vec::new(),
            extras: Vec::new(),
            age: String::new(),
            warning: false,
            automated: false,
            line: String::new(),
        };
        let picture = Picture {
            rows: vec![
                row(RowKind::Issue, "ready"),
                row(RowKind::Issue, "-"),
                row(RowKind::Issue, "blocked"),
                row(RowKind::Pr, "-"),
            ],
            summary: crate::queue::Summary {
                issues: 3,
                prs: 1,
                human: 0,
                warnings: 0,
                repos: 3,
                not_read: 0,
            },
        };
        let note = "o/r: 41 more questions pending (at most 5 per run)".to_owned();
        let event = poll_event(&picture, vec!["r#1: ready".into()], vec![note.clone()]);
        assert_eq!(
            event,
            Event::Poll {
                repos: 3,
                classified: 2,
                unclassified: 1,
                labels_set: vec!["r#1: ready".into()],
                notes: vec![note],
            }
        );
        // The notes are their own field, so the app never lists them as set labels (#337).
        let line = Record::new(Component::Classifier, event).to_line().unwrap();
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["labels_set"], serde_json::json!(["r#1: ready"]));
        assert_eq!(
            value["notes"][0],
            "o/r: 41 more questions pending (at most 5 per run)"
        );
    }

    #[test]
    fn poll_records_without_notes_still_read() {
        let line = r#"{"v":1,"at":"2026-11-16T07:02:52Z","component":"classifier","version":"0.1.0","event":"poll","repos":35,"classified":2,"unclassified":692,"labels_set":[]}"#;
        let record: Record = serde_json::from_str(line).unwrap();
        assert!(matches!(record.event, Event::Poll { ref notes, .. } if notes.is_empty()));
    }
}
