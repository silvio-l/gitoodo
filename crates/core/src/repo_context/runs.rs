//! The runs of the context optimisation, the measured context size per repository and the rule
//! that says when a repository is due (#2241).
//!
//! A run is recorded once its pull request is open (`open`), or as `empty` when the answer
//! changed nothing, or as `failed` when the pull request could not be opened. An open run is
//! refreshed from the forge (`merged`, `closed`); while it is open the repository gets no new
//! run. The size is measured on every precheck; its `baseline` is the first measurement after
//! the last settled run, so growth is measured against what the last run left.

use super::plan::Skip;
use crate::memory::{MemoryError, Store, now};
use rusqlite::{OptionalExtension as _, Row, params};
use serde::{Deserialize, Serialize};

/// At most one run per repository in this many days (failed runs do not count).
pub const MIN_DAYS: i64 = 7;
/// The files grew clearly: by this share over the baseline, in percent …
pub const GROWTH_PERCENT: usize = 20;
/// … and by at least this many tokens.
pub const GROWTH_TOKENS: usize = 300;

/// Where a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Its pull request is open: the repository gets no new run.
    Open,
    Merged,
    /// Closed without merging.
    Closed,
    /// The answer changed no file: no pull request.
    Empty,
    /// The pull request could not be opened.
    Failed,
    /// Only local context files changed: proposals wait for a person, no pull request (#2545).
    Proposed,
}

impl RunState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Merged => "merged",
            Self::Closed => "closed",
            Self::Empty => "empty",
            Self::Failed => "failed",
            Self::Proposed => "proposed",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "open" => Self::Open,
            "merged" => Self::Merged,
            "closed" => Self::Closed,
            "empty" => Self::Empty,
            "failed" => Self::Failed,
            "proposed" => Self::Proposed,
            _ => return None,
        })
    }
}

/// One file's tokens before and after a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTokens {
    pub path: String,
    pub before: usize,
    pub after: usize,
}

/// What a run did, as stored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub tokens_before: usize,
    pub tokens_after: usize,
    #[serde(default)]
    pub files: Vec<FileTokens>,
    #[serde(default)]
    pub changes: usize,
    #[serde(default)]
    pub notes_taken: Vec<i64>,
    #[serde(default)]
    pub notes_skipped: Vec<Skip>,
    /// Contradictions reported to a person (#2241).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub conflicts: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Run {
    pub id: i64,
    pub account: String,
    pub repo: String,
    pub at: String,
    pub state: RunState,
    #[serde(flatten)]
    pub record: RunRecord,
}

/// The last measured context of one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub at: String,
    pub tokens: usize,
    /// The size after the last settled run (its first measurement), the measure of growth.
    pub baseline: Option<usize>,
    pub files: Vec<FileSize>,
}

/// One context file's measured tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSize {
    pub path: String,
    pub tokens: usize,
}

const RUN_COLUMNS: &str = "id, account, repo, at, state, run";

fn run_from(row: &Row<'_>) -> rusqlite::Result<Run> {
    let state: String = row.get(4)?;
    let run: String = row.get(5)?;
    Ok(Run {
        id: row.get(0)?,
        account: row.get(1)?,
        repo: row.get(2)?,
        at: row.get(3)?,
        state: RunState::parse(&state).unwrap_or(RunState::Failed),
        record: serde_json::from_str(&run).unwrap_or_default(),
    })
}

fn to_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Store {
    /// Records a run of `repo` of `account` and marks the notes it took or skipped as handled by
    /// it, so they wait no longer. Returns the run's id.
    ///
    /// # Errors
    /// The write fails.
    pub fn record_context_run(
        &mut self,
        (account, repo): (&str, &str),
        state: RunState,
        record: &RunRecord,
    ) -> Result<i64, MemoryError> {
        let tx = self.begin_write()?;
        tx.execute(
            "INSERT INTO context_runs (account, repo, at, state, run) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                account,
                repo,
                now(),
                state.as_str(),
                serde_json::to_string(record).unwrap_or_else(|_| "{}".into())
            ],
        )?;
        let id = tx.last_insert_rowid();
        if state != RunState::Failed {
            let handled = record
                .notes_taken
                .iter()
                .copied()
                .chain(record.notes_skipped.iter().map(|s| s.note));
            for note in handled {
                tx.execute(
                    "UPDATE repo_notes SET run_id = ?1
                     WHERE id = ?2 AND account = ?3 AND repo = ?4 AND run_id IS NULL",
                    params![id, note, account, repo],
                )?;
            }
        }
        if state != RunState::Open {
            Self::settle_baseline(&tx, account, repo)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Sets the state of run `id` (an open run's pull request was merged or closed).
    ///
    /// # Errors
    /// The run is missing or the write fails.
    pub fn set_context_run_state(&mut self, id: i64, state: RunState) -> Result<(), MemoryError> {
        let tx = self.begin_write()?;
        let found: Option<(String, String)> = tx
            .query_row(
                "SELECT account, repo FROM context_runs WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (account, repo) = found.ok_or(MemoryError::NotFound(id))?;
        tx.execute(
            "UPDATE context_runs SET state = ?2 WHERE id = ?1",
            params![id, state.as_str()],
        )?;
        if state != RunState::Open {
            Self::settle_baseline(&tx, &account, &repo)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// A settled run starts a new baseline: the next measurement.
    fn settle_baseline(
        tx: &rusqlite::Transaction<'_>,
        account: &str,
        repo: &str,
    ) -> Result<(), MemoryError> {
        tx.execute(
            "UPDATE context_sizes SET baseline = NULL WHERE account = ?1 AND repo = ?2",
            params![account, repo],
        )?;
        Ok(())
    }

    /// The runs of `repo` of `account`, newest first.
    ///
    /// # Errors
    /// The read fails.
    pub fn context_runs(&self, account: &str, repo: &str) -> Result<Vec<Run>, MemoryError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {RUN_COLUMNS} FROM context_runs WHERE account = ?1 AND repo = ?2
             ORDER BY id DESC"
        ))?;
        let rows = stmt.query_map(params![account, repo], run_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every open run of every repository.
    ///
    /// # Errors
    /// The read fails.
    pub fn open_context_runs(&self) -> Result<Vec<Run>, MemoryError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {RUN_COLUMNS} FROM context_runs WHERE state = 'open' ORDER BY id"
        ))?;
        let rows = stmt.query_map([], run_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Records the measured context of `repo` of `account`; the first measurement after a settled
    /// run becomes the baseline.
    ///
    /// # Errors
    /// The write fails.
    pub fn record_context_size(
        &mut self,
        (account, repo): (&str, &str),
        files: &[FileSize],
    ) -> Result<Size, MemoryError> {
        let tokens: usize = files.iter().map(|f| f.tokens).sum();
        let tx = self.begin_write()?;
        tx.execute(
            "INSERT INTO context_sizes (account, repo, at, tokens, baseline, files)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5)
             ON CONFLICT (account, repo) DO UPDATE SET at = excluded.at, tokens = excluded.tokens,
                 files = excluded.files, baseline = coalesce(baseline, excluded.tokens)",
            params![
                account,
                repo,
                now(),
                to_i64(tokens),
                serde_json::to_string(files).unwrap_or_else(|_| "[]".into())
            ],
        )?;
        tx.commit()?;
        self.context_size(account, repo)?
            .ok_or_else(|| MemoryError::Io("the size was not recorded".into()))
    }

    /// The last measured context of `repo` of `account`.
    ///
    /// # Errors
    /// The read fails.
    pub fn context_size(&self, account: &str, repo: &str) -> Result<Option<Size>, MemoryError> {
        Ok(self
            .conn()
            .query_row(
                "SELECT at, tokens, baseline, files FROM context_sizes
                 WHERE account = ?1 AND repo = ?2",
                params![account, repo],
                |r| {
                    let tokens: i64 = r.get(1)?;
                    let baseline: Option<i64> = r.get(2)?;
                    let files: String = r.get(3)?;
                    Ok(Size {
                        at: r.get(0)?,
                        tokens: usize::try_from(tokens).unwrap_or(0),
                        baseline: baseline.and_then(|b| usize::try_from(b).ok()),
                        files: serde_json::from_str(&files).unwrap_or_default(),
                    })
                },
            )
            .optional()?)
    }
}

/// Why a repository is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "reason")]
pub enum Due {
    /// A person asked (`gitoodo context optimize request`).
    Requested,
    /// Notes wait.
    Notes { count: usize },
    /// The files grew clearly since the last run.
    Grown { baseline: usize, tokens: usize },
}

/// Why a repository is not due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "reason")]
pub enum NotDue {
    /// The repository's switch is off.
    Off,
    /// Its context pull request is open.
    OpenPull { pull: Option<u64> },
    /// It had a run in the last [`MIN_DAYS`] days.
    Recent,
    /// No notes wait and the files did not grow clearly.
    Nothing,
}

/// What the rule looks at for one repository.
#[derive(Debug, Clone, Default)]
pub struct Facts<'a> {
    pub enabled: bool,
    /// Its runs, newest first.
    pub runs: &'a [Run],
    pub waiting_notes: usize,
    pub requested: bool,
    pub size: Option<&'a Size>,
}

/// Whether the files grew clearly over their baseline.
#[must_use]
pub fn grown(size: &Size) -> bool {
    size.baseline.is_some_and(|base| {
        size.tokens >= base + GROWTH_TOKENS && size.tokens * 100 >= base * (100 + GROWTH_PERCENT)
    })
}

/// Whether a repository is due at `now`. The switch and an open pull request always hold; a
/// request skips the weekly limit and the notes/growth condition.
///
/// # Errors
/// Never; `Err` says why it is not due.
pub fn due(facts: &Facts<'_>, now: jiff::Timestamp) -> Result<Due, NotDue> {
    if !facts.enabled {
        return Err(NotDue::Off);
    }
    if let Some(open) = facts.runs.iter().find(|r| r.state == RunState::Open) {
        return Err(NotDue::OpenPull {
            pull: open.record.pull,
        });
    }
    if facts.requested {
        return Ok(Due::Requested);
    }
    let recent = facts
        .runs
        .iter()
        .filter(|r| r.state != RunState::Failed)
        .filter_map(|r| r.at.parse::<jiff::Timestamp>().ok())
        .any(|at| now.duration_since(at).as_secs() < MIN_DAYS * 24 * 60 * 60);
    if recent {
        return Err(NotDue::Recent);
    }
    if facts.waiting_notes > 0 {
        return Ok(Due::Notes {
            count: facts.waiting_notes,
        });
    }
    match facts.size {
        Some(size) if grown(size) => Ok(Due::Grown {
            baseline: size.baseline.unwrap_or_default(),
            tokens: size.tokens,
        }),
        _ => Err(NotDue::Nothing),
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[cfg(test)]
mod tests;
