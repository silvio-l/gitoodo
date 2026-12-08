//! What the review knows per issue, in `<state dir>/pr-review.json` (keyed like the leases,
//! `<account>/<owner/repo>#n`), and what the dispatcher does with it before a merge ([`gate`]).
//!
//! A record holds the last result: the head and the diff fingerprint it belongs to, the findings
//! still open, which important ones went to the worker, the summary comment and what the review
//! used. No prompt, no answer text of the agent beyond the findings, no token.

use super::Mode;
use super::findings::Finding;
use super::report::Failure;
use super::{Level, Severity};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "pr-review.json";

/// Records untouched this long are dropped on the next write.
const KEEP_SECS: i64 = 30 * 24 * 3600;

/// A review that could not run is tried again after this long.
pub const RETRY_AFTER_SECS: i64 = 10 * 60;

/// Failed tries on one head before the review gives up on it (and, when it must pass, a person
/// is asked).
pub const MAX_TRIES: u32 = 3;

/// In "report only" the merge waits at most this long for a review that has not finished.
pub const REPORT_WAIT_SECS: i64 = 45 * 60;

/// `true` when in `mode` the merge no longer waits for a review after `waited` seconds: in
/// "report only" once [`REPORT_WAIT_SECS`] have passed, so [`gate`] passes without a record for
/// the head and starts no new review.
#[must_use]
pub fn report_wait_over(mode: Mode, waited: i64) -> bool {
    mode == Mode::Report && waited >= REPORT_WAIT_SECS
}

/// How a review of one head ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// It ran; the findings are in the record (possibly none).
    Reviewed,
    /// It could not run.
    Failed { failure: Failure },
}

/// What one review (or several, summed) used, as the agents reported it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Spent {
    pub calls: u64,
    pub input: u64,
    pub output: u64,
    /// The sum of the costs the agents reported (only the calls that reported one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Calls whose agent reported no cost: with one of them the total cost is unknown (#2386).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub uncosted: u64,
}

const fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Spent {
    /// Counts one call with its `usage`.
    pub fn add(&mut self, usage: &crate::triage::agent::Usage) {
        self.calls += 1;
        self.input += usage.input;
        self.output += usage.output;
        match usage.cost_usd {
            Some(cost) => self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + cost),
            None => self.uncosted += 1,
        }
    }

    /// Adds what `other` used.
    pub fn absorb(&mut self, other: &Self) {
        self.calls += other.calls;
        self.input += other.input;
        self.output += other.output;
        self.uncosted += other.uncosted;
        if let Some(cost) = other.cost_usd {
            self.cost_usd = Some(self.cost_usd.unwrap_or(0.0) + cost);
        }
    }

    /// The cost, only when every call reported its own: a part is never shown as the whole.
    #[must_use]
    pub fn cost(&self) -> Option<f64> {
        self.cost_usd
            .filter(|_| self.uncosted == 0 && self.calls > 0)
    }

    /// Input and output tokens together.
    #[must_use]
    pub const fn tokens(&self) -> u64 {
        self.input + self.output
    }
}

/// What one review run used (#2386): when it ended, how long it took, on which head and level,
/// whether a person forced it, whether it failed, and its calls, tokens and cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Unix seconds of its end.
    pub at: i64,
    /// Seconds from the first call to the last answer.
    pub secs: u64,
    pub head: String,
    pub level: Level,
    /// A person asked for it on a state the review had already answered.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forced: bool,
    /// The run ended without a result (its calls still count).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    pub spent: Spent,
}

/// The review state of one issue's pull request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub pull: u64,
    /// The head the outcome belongs to.
    pub head: String,
    /// The fingerprint of the diff the findings belong to (empty after a failure before it was
    /// read).
    #[serde(default)]
    pub fingerprint: String,
    pub level: Level,
    pub outcome: Outcome,
    /// The findings the last review left open.
    #[serde(default)]
    pub findings: Vec<Finding>,
    /// Important findings handed to the worker (they start no second round for the same head).
    #[serde(default)]
    pub handed: BTreeSet<String>,
    /// Failed tries in a row on `head`.
    #[serde(default)]
    pub tries: u32,
    /// The summary comment on the conversation, edited by every later review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<u64>,
    #[serde(default)]
    pub summary_url: String,
    /// Reviews that ran the agent (not the ones a same diff answered).
    #[serde(default)]
    pub runs: u32,
    /// What all runs on this pull request used together.
    #[serde(default)]
    pub spent: Spent,
    /// What the last run that reviewed used on its own (#2386).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Usage>,
    /// Unix seconds of the last change.
    pub at: i64,
}

impl Record {
    /// A record of pull request `pull` before its first review.
    #[must_use]
    pub fn new(pull: u64, level: Level, now: i64) -> Self {
        Self {
            pull,
            head: String::new(),
            fingerprint: String::new(),
            level,
            outcome: Outcome::Failed {
                failure: Failure::Agent,
            },
            findings: Vec::new(),
            handed: BTreeSet::new(),
            tries: 0,
            summary: None,
            summary_url: String::new(),
            runs: 0,
            spent: Spent::default(),
            last: None,
            at: now,
        }
    }

    /// The important findings not handed to the worker yet.
    #[must_use]
    pub fn to_hand_over(&self) -> Vec<&Finding> {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Important && !self.handed.contains(&f.id))
            .collect()
    }

    /// Whether the review passed on `head`: it ran there and left nothing important open.
    #[must_use]
    pub fn passed(&self, head: &str) -> bool {
        self.head == head
            && self.outcome == Outcome::Reviewed
            && super::findings::important(&self.findings) == 0
    }
}

pub type Records = BTreeMap<String, Record>;

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Reads the file; a missing or broken one holds no record.
#[must_use]
pub fn load(state_dir: &Path) -> Records {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(state_dir: &Path, records: &Records) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(records).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// The record of `key`, if any.
#[must_use]
pub fn get(state_dir: &Path, key: &str) -> Option<Record> {
    load(state_dir).remove(key)
}

/// Stores `record` under `key`; old records go.
///
/// # Errors
/// The file cannot be written.
pub fn put(state_dir: &Path, key: &str, record: Record) -> std::io::Result<()> {
    let _guard = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = record.at;
    let mut records = load(state_dir);
    records.insert(key.to_owned(), record);
    records.retain(|_, r| now - r.at <= KEEP_SECS);
    save(state_dir, &records)
}

/// Drops the record of `key` (its pull request merged or closed).
///
/// # Errors
/// The file cannot be written.
pub fn clear(state_dir: &Path, key: &str) -> std::io::Result<()> {
    let _guard = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut records = load(state_dir);
    if records.remove(key).is_some() {
        save(state_dir, &records)?;
    }
    Ok(())
}

/// What the dispatcher does before it tries a merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    /// The merge may go on.
    Pass,
    /// Start a review of the head (the review itself sees whether the diff changed).
    Start,
    /// A review runs or waits for its retry: no merge attempt yet.
    Wait,
    /// The review found important points the worker has not had: hand them over.
    HandOver,
    /// The review must pass and did not (important points stay, or it could not run
    /// [`MAX_TRIES`] times): no merge; `failed` when it could not run.
    Hold { failed: bool },
}

/// Whether a review of the issue runs now, and whether a person forced one on the head
/// ([`super::rerun`], #2386).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Now {
    pub running: bool,
    pub forced: bool,
}

/// What the dispatcher does for pull request `pull` at `head` in `mode`: `now.running` while a
/// review of this issue runs, `now.forced` when a person asked to review the head again,
/// `waited` the seconds since the dispatcher waits for this merge.
#[must_use]
pub fn gate(
    record: Option<&Record>,
    (pull, head): (u64, &str),
    mode: Mode,
    now_is: Now,
    (now, waited): (i64, i64),
) -> Gate {
    if mode == Mode::Off {
        return Gate::Pass;
    }
    let late = report_wait_over(mode, waited);
    if now_is.running {
        return if late { Gate::Pass } else { Gate::Wait };
    }
    // A forced run starts whatever the last result says; it waits only for a running review.
    if now_is.forced {
        return Gate::Start;
    }
    let Some(record) = record.filter(|r| r.pull == pull && r.head == head) else {
        return if late { Gate::Pass } else { Gate::Start };
    };
    match record.outcome {
        Outcome::Failed { .. } => {
            if mode == Mode::Report {
                Gate::Pass
            } else if record.tries >= MAX_TRIES {
                Gate::Hold { failed: true }
            } else if now - record.at >= RETRY_AFTER_SECS {
                Gate::Start
            } else {
                Gate::Wait
            }
        }
        Outcome::Reviewed => {
            if !record.to_hand_over().is_empty() {
                Gate::HandOver
            } else if mode == Mode::Require && !record.passed(head) {
                Gate::Hold { failed: false }
            } else {
                Gate::Pass
            }
        }
    }
}

static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Drops only issues confirmed closed beyond the hygiene grace period whose records
/// still match the snapshot taken before the forge queries.
///
/// # Errors
/// The state file cannot be written.
pub fn prune_closed(
    state_dir: &Path,
    closed: &std::collections::BTreeSet<String>,
    observed: &Records,
) -> std::io::Result<()> {
    let _guard = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut records = load(state_dir);
    let before = records.len();
    records.retain(|key, value| !closed.contains(key) || observed.get(key) != Some(value));
    if records.len() != before {
        save(state_dir, &records)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr_review::Lens;

    fn finding(id: &str, severity: Severity) -> Finding {
        Finding {
            id: id.into(),
            path: "a.rs".into(),
            line: Some(1),
            end_line: None,
            severity,
            title: "t".into(),
            detail: String::new(),
            lenses: [Lens::Logic].into(),
            inline: true,
        }
    }

    fn reviewed(findings: Vec<Finding>) -> Record {
        Record {
            head: "h1".into(),
            outcome: Outcome::Reviewed,
            findings,
            ..Record::new(7, Level::Standard, 100)
        }
    }

    const AT: (u64, &str) = (7, "h1");
    const RUNNING: Now = Now {
        running: true,
        forced: false,
    };
    const FORCED: Now = Now {
        running: false,
        forced: true,
    };

    /// Contract (#2386): a forced run starts on a head the review already answered, even with
    /// its result passing, and waits for a review that runs.
    #[test]
    fn a_forced_run_starts_on_an_answered_head() {
        let clean = reviewed(Vec::new());
        assert_eq!(
            gate(Some(&clean), AT, Mode::Report, Now::default(), (0, 0)),
            Gate::Pass
        );
        assert_eq!(
            gate(Some(&clean), AT, Mode::Report, FORCED, (0, 0)),
            Gate::Start
        );
        assert_eq!(
            gate(Some(&clean), AT, Mode::Require, FORCED, (0, 0)),
            Gate::Start
        );
        let both = Now {
            running: true,
            forced: true,
        };
        assert_eq!(
            gate(Some(&clean), AT, Mode::Require, both, (0, 0)),
            Gate::Wait
        );
        assert_eq!(
            gate(Some(&clean), AT, Mode::Off, FORCED, (0, 0)),
            Gate::Pass
        );
    }

    #[test]
    fn off_passes_and_a_new_head_starts_a_review() {
        assert_eq!(
            gate(None, AT, Mode::Off, Now::default(), (0, 0)),
            Gate::Pass
        );
        assert_eq!(
            gate(None, AT, Mode::Report, Now::default(), (0, 0)),
            Gate::Start
        );
        let old = reviewed(Vec::new());
        assert_eq!(
            gate(Some(&old), (7, "h2"), Mode::Require, Now::default(), (0, 0)),
            Gate::Start
        );
        assert_eq!(gate(None, AT, Mode::Report, RUNNING, (0, 60)), Gate::Wait);
    }

    /// Contract (#2134): "report only" never holds the merge for long or for a review that
    /// cannot run; "must pass" merges only after a passed review of this head.
    #[test]
    fn report_only_never_blocks_and_must_pass_does() {
        assert_eq!(
            gate(None, AT, Mode::Report, RUNNING, (0, REPORT_WAIT_SECS)),
            Gate::Pass
        );
        assert_eq!(
            gate(None, AT, Mode::Require, RUNNING, (0, REPORT_WAIT_SECS * 10)),
            Gate::Wait
        );
        let mut failed = Record {
            head: "h1".into(),
            tries: 1,
            ..Record::new(7, Level::Standard, 100)
        };
        assert_eq!(
            gate(Some(&failed), AT, Mode::Report, Now::default(), (100, 0)),
            Gate::Pass
        );
        assert_eq!(
            gate(Some(&failed), AT, Mode::Require, Now::default(), (100, 0)),
            Gate::Wait
        );
        assert_eq!(
            gate(
                Some(&failed),
                AT,
                Mode::Require,
                Now::default(),
                (100 + RETRY_AFTER_SECS, 0)
            ),
            Gate::Start
        );
        failed.tries = MAX_TRIES;
        assert_eq!(
            gate(
                Some(&failed),
                AT,
                Mode::Require,
                Now::default(),
                (100 + RETRY_AFTER_SECS, 0)
            ),
            Gate::Hold { failed: true }
        );
        let clean = reviewed(vec![finding("n", Severity::Note)]);
        assert_eq!(
            gate(Some(&clean), AT, Mode::Require, Now::default(), (0, 0)),
            Gate::Pass
        );
    }

    #[test]
    fn important_findings_go_to_the_worker_once() {
        let mut record = reviewed(vec![
            finding("i", Severity::Important),
            finding("n", Severity::Note),
        ]);
        assert_eq!(
            gate(Some(&record), AT, Mode::Report, Now::default(), (0, 0)),
            Gate::HandOver
        );
        assert_eq!(record.to_hand_over().len(), 1);
        record.handed.insert("i".into());
        // The worker had them and this head still has them: report merges, must-pass holds.
        assert_eq!(
            gate(Some(&record), AT, Mode::Report, Now::default(), (0, 0)),
            Gate::Pass
        );
        assert_eq!(
            gate(Some(&record), AT, Mode::Require, Now::default(), (0, 0)),
            Gate::Hold { failed: false }
        );
    }

    #[test]
    fn a_record_round_trips_until_it_is_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let record = reviewed(vec![finding("i", Severity::Important)]);
        put(dir.path(), "a/o/r#1", record.clone()).unwrap();
        assert_eq!(get(dir.path(), "a/o/r#1"), Some(record));
        clear(dir.path(), "a/o/r#1").unwrap();
        assert_eq!(get(dir.path(), "a/o/r#1"), None);
    }
}
