//! Activity log of every forge write the orchestrator makes (#568): labels, comments,
//! milestones, merges, closes. Append-only JSON lines in `<state dir>/activity/forge-writes.jsonl`
//! shared by the classifier, the dispatcher and the worker tools; the app reads it over IPC.
//!
//! Every text passes through the log redaction on the way to the file, so a token never reaches
//! a record. The file is bounded: past [`MAX_BYTES`] the older half is replaced by the newest
//! half, so a long-running machine never grows it without limit. Append and trim run under an
//! exclusive lock on `<file>.lock`, so the processes sharing the file never lose or interleave
//! each other's lines (#749).

use crate::logging::redact::clean_field;
use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// Format version of a record; readers skip records of another version.
pub const FORMAT: u32 = 1;
/// Once the file grows past this size, only its newest half is kept.
pub const MAX_BYTES: u64 = 512 * 1024;
/// File name below `<state dir>/activity/`.
pub const FILE_NAME: &str = "forge-writes.jsonl";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteRecord {
    pub v: u32,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// `owner/name`; empty for writes that belong to no repository yet.
    pub repo: String,
    /// Issue or pull number the write touched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u64>,
    /// What was done: `label_add`, `label_remove`, `comment`, `close`, `merge`, ...
    pub action: String,
    /// Label names, milestone, title: what the action carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Who did it and why, e.g. `classifier`, `dispatcher: merge`.
    pub reason: String,
    /// `false` when the forge refused or the call failed.
    pub ok: bool,
}

impl WriteRecord {
    #[must_use]
    pub fn new(
        repo: &str,
        item: Option<u64>,
        action: &str,
        detail: Option<String>,
        reason: &str,
        ok: bool,
    ) -> Self {
        Self {
            v: FORMAT,
            at: OffsetDateTime::now_utc(),
            repo: repo.to_owned(),
            item,
            action: action.to_owned(),
            detail,
            reason: reason.to_owned(),
            ok,
        }
    }

    /// The record as written: texts redacted, control characters escaped, length capped.
    #[must_use]
    pub fn cleaned(mut self) -> Self {
        self.repo = clean_field(&self.repo);
        self.action = clean_field(&self.action);
        self.detail = self.detail.as_deref().map(clean_field);
        self.reason = clean_field(&self.reason);
        self
    }
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join("activity").join(FILE_NAME)
}

/// Appends `record` (cleaned) and trims the file when it grew past [`MAX_BYTES`].
///
/// # Errors
/// The folder or file cannot be written.
pub fn append(path: &Path, record: &WriteRecord) -> std::io::Result<()> {
    let line = serde_json::to_string(&record.clone().cleaned()).map_err(std::io::Error::other)?;
    append_line(path, &line, MAX_BYTES)
}

#[cfg(unix)]
fn private_options() -> std::fs::OpenOptions {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut options = std::fs::OpenOptions::new();
    options.mode(0o600);
    options
}

/// Elsewhere the file inherits the profile folder's access rules.
#[cfg(not(unix))]
fn private_options() -> std::fs::OpenOptions {
    std::fs::OpenOptions::new()
}

/// Appends one JSON line (0600) and keeps only the newest half once the file passed `max_bytes`.
/// Several processes may append to the same file: the whole step holds an exclusive lock on the
/// sidecar `<file>.lock` (advisory, `flock` / `LockFileEx`), so a trim never drops a line another
/// process appended in between. Readers need no lock: the trim replaces the file atomically.
///
/// # Errors
/// The folder, the lock or the file cannot be written.
pub(crate) fn append_line(path: &Path, line: &str, max_bytes: u64) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = line.to_owned();
    line.push('\n');
    let mut lock_name = path.as_os_str().to_owned();
    lock_name.push(".lock");
    let lock = private_options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(PathBuf::from(lock_name))?;
    lock.lock()?;
    let mut file = private_options().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())?;
    drop(file);
    if std::fs::metadata(path)?.len() > max_bytes {
        trim(path, max_bytes)?;
    }
    // Dropping the handle releases the lock.
    drop(lock);
    Ok(())
}

fn trim(path: &Path, max_bytes: u64) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path)?;
    let budget = usize::try_from(max_bytes / 2).unwrap_or(usize::MAX);
    let mut kept = 0;
    let mut start = text.len();
    for line in text.lines().rev() {
        kept += line.len() + 1;
        if kept > budget {
            break;
        }
        start -= line.len() + 1;
    }
    let tmp = path.with_extension("jsonl.tmp");
    std::fs::write(&tmp, &text[start..])?;
    std::fs::rename(&tmp, path)
}

/// Appends under `state_dir`; a failure is only reported on stderr, since the log must never stop
/// a service.
pub fn record_in(state_dir: &Path, record: &WriteRecord) {
    if let Err(err) = append(&path_in(state_dir), record) {
        tracing::warn!(event = "activity.forge_write_not_logged", error = %err, "forge write not logged");
    }
}

/// The last `max` readable records, newest first. A missing file is an empty log; unreadable
/// lines and records of another format version are skipped.
#[must_use]
pub fn read_recent(state_dir: &Path, max: usize) -> Vec<WriteRecord> {
    let Ok(text) = std::fs::read_to_string(path_in(state_dir)) else {
        return Vec::new();
    };
    text.lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<WriteRecord>(line).ok())
        .filter(|r| r.v == FORMAT)
        .take(max)
        .collect()
}

/// The label changes `reason` made at or after `since`, oldest first, as the status view lists
/// them: `owner/name#n: +a, b` for added and `owner/name#n: -a` for removed labels (#735).
/// Failed writes and writes without an issue are left out.
#[must_use]
pub fn label_changes(records: &[WriteRecord], reason: &str, since: OffsetDateTime) -> Vec<String> {
    let mut changes: Vec<String> = records
        .iter()
        .filter(|r| r.ok && r.reason == reason && r.at >= since)
        .filter_map(|r| {
            let sign = match r.action.as_str() {
                "label_add" => '+',
                "label_remove" => '-',
                _ => return None,
            };
            let item = r.item?;
            let detail = r.detail.as_deref().unwrap_or_default();
            Some(format!("{}#{item}: {sign}{detail}", r.repo))
        })
        .collect();
    // `read_recent` lists newest first; the poll record keeps the order they happened in.
    changes.reverse();
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_changes_of_one_writer_since_a_moment() {
        let at = |s: i64| OffsetDateTime::from_unix_timestamp(1_800_000_000 + s).unwrap();
        let rec = |s, item, action: &str, detail: Option<&str>, reason: &str, ok| WriteRecord {
            v: FORMAT,
            at: at(s),
            repo: "o/n".into(),
            item,
            action: action.into(),
            detail: detail.map(str::to_owned),
            reason: reason.into(),
            ok,
        };
        // Newest first, as `read_recent` returns them.
        let records = vec![
            rec(9, Some(4), "label_add", Some("ready"), "dispatcher", true),
            rec(
                8,
                Some(3),
                "label_add",
                Some("gitoodo"),
                "classifier",
                false,
            ),
            rec(
                7,
                Some(2),
                "label_remove",
                Some("needs-human"),
                "classifier",
                true,
            ),
            rec(6, Some(2), "comment", None, "classifier", true),
            rec(
                5,
                Some(1),
                "label_add",
                Some("gitoodo, needs-human"),
                "classifier",
                true,
            ),
            rec(1, Some(9), "label_add", Some("old"), "classifier", true),
        ];
        assert_eq!(
            label_changes(&records, "classifier", at(5)),
            vec![
                "o/n#1: +gitoodo, needs-human".to_owned(),
                "o/n#2: -needs-human".to_owned(),
            ]
        );
    }

    #[test]
    fn records_round_trip_newest_first_and_never_hold_a_token() {
        let dir = tempfile::tempdir().unwrap();
        let token = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");
        record_in(
            dir.path(),
            &WriteRecord::new(
                "o/n",
                Some(1),
                "label_add",
                Some("ready".into()),
                "classifier",
                true,
            ),
        );
        record_in(
            dir.path(),
            &WriteRecord::new(
                "o/n",
                Some(2),
                "comment",
                Some(format!("Bearer {token}")),
                "dispatcher",
                false,
            ),
        );
        let records = read_recent(dir.path(), 10);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].item, Some(2));
        assert!(!records[0].ok);
        assert_eq!(records[1].action, "label_add");
        let raw = std::fs::read_to_string(path_in(dir.path())).unwrap();
        assert!(!raw.contains(token), "{raw}");
    }

    #[test]
    fn the_file_stays_bounded_and_keeps_the_newest_records() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        let detail = "x".repeat(400);
        for n in 0..2500u64 {
            append(
                &path,
                &WriteRecord::new("o/n", Some(n), "label_add", Some(detail.clone()), "t", true),
            )
            .unwrap();
        }
        let size = std::fs::metadata(&path).unwrap().len();
        assert!(size <= MAX_BYTES + 1024, "{size}");
        let newest = read_recent(dir.path(), 1);
        assert_eq!(newest[0].item, Some(2499));
    }

    /// Several writers (threads standing in for the app, classifier and dispatcher) append to
    /// one file at once: without trimming, no line is lost; with trimming, every line stays
    /// whole and the file stays bounded.
    #[test]
    fn concurrent_writers_lose_nothing_and_never_interleave() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path());
        let writers = 6_u64;
        let each = 150_u64;
        let run = |path: &Path, max: u64| {
            std::thread::scope(|scope| {
                for w in 0..writers {
                    scope.spawn(move || {
                        for n in 0..each {
                            let line = serde_json::to_string(&WriteRecord::new(
                                "o/n",
                                Some(w * 1000 + n),
                                "comment",
                                Some("y".repeat(200)),
                                "t",
                                true,
                            ))
                            .unwrap();
                            append_line(path, &line, max).unwrap();
                        }
                    });
                }
            });
        };
        run(&path, u64::MAX);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.lines().count(),
            usize::try_from(writers * each).unwrap()
        );
        let other = dir.path().join("activity/trimmed.jsonl");
        run(&other, 16 * 1024);
        let text = std::fs::read_to_string(&other).unwrap();
        assert!(text.len() <= 16 * 1024 + 1024, "{}", text.len());
        for line in text.lines() {
            serde_json::from_str::<WriteRecord>(line).unwrap();
        }
    }
}
