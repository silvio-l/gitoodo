//! Per-issue approval state kept in `<state dir>/pr-approvals.json` (#2135): remembers the
//! commit-to-diff-fingerprint map (so a rebase with identical diff keeps earlier approvals valid),
//! each observed review’s fingerprint, and the single PR note comment id.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "pr-approvals.json";

/// Records untouched for this long are dropped on the next write.
const KEEP_SECS: i64 = 30 * 24 * 3600;

/// Diff binding of a review whose approved diff cannot be told (fills no seat).
pub const UNKNOWN_DIFF: &str = "unknown";

/// Maximum commit-to-fingerprint entries kept per pull request.
const MAX_FINGERPRINTS: usize = 30;

/// Stored approval state for one issue's pull request.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub pull: u64,
    #[serde(default)]
    pub head: String,
    #[serde(default)]
    pub fingerprint: String,
    /// Observed `commit_sha -> diff_fingerprint` for this pull request.
    #[serde(default)]
    pub fingerprints: BTreeMap<String, String>,
    /// Diff observed for each distinct forge review, including across retargets.
    #[serde(default)]
    pub review_fingerprints: BTreeMap<String, String>,
    /// The single PR note comment id (edited on updates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_id: Option<u64>,
    #[serde(default)]
    pub note_url: String,
    /// Last published note body hash/text so unchanged rounds do not edit the comment.
    #[serde(default)]
    pub last_note: String,
    /// Last published `(head, state, description)` so unchanged rounds do not re-post the status.
    #[serde(default)]
    pub last_status: String,
    /// Unix seconds of the last update.
    pub at: i64,
}

impl Record {
    #[must_use]
    pub fn new(pull: u64, now: i64) -> Self {
        Self {
            pull,
            at: now,
            ..Self::default()
        }
    }

    /// Binds each review seen for the first time to the diff it approved, then records this poll.
    ///
    /// A review on an older commit takes the diff last seen for that commit. A review on the
    /// current head counts for the current diff only when Gitoodo already saw this head with this
    /// diff: when the head is new to the record, or the same head now shows a different diff (the
    /// target branch changed), the forge does not say which diff the person saw, so the review is
    /// bound to [`UNKNOWN_DIFF`] and fills no seat. A review given after this poll binds cleanly.
    pub(super) fn bind_reviews(
        &mut self,
        reviews: &[super::ForgeApproval],
        head: &str,
        fingerprint: &str,
    ) {
        let head_unchanged = self
            .fingerprints
            .get(head)
            .is_some_and(|fp| fp == fingerprint);
        for review in reviews {
            if review.commit_id.is_empty()
                || review.id.is_empty()
                || self.review_fingerprints.contains_key(&review.id)
            {
                continue;
            }
            let reviewed = if review.commit_id == head {
                if head_unchanged {
                    fingerprint
                } else {
                    UNKNOWN_DIFF
                }
            } else {
                match self.fingerprints.get(&review.commit_id) {
                    Some(fp) => fp.as_str(),
                    None => UNKNOWN_DIFF,
                }
            };
            self.review_fingerprints
                .insert(review.id.clone(), reviewed.to_owned());
        }
        self.record_head(head, fingerprint);
    }

    /// Records the current `(head, fingerprint)` pair, keeping the map bounded.
    pub fn record_head(&mut self, head: &str, fingerprint: &str) {
        self.head = head.to_owned();
        self.fingerprint = fingerprint.to_owned();
        if !head.is_empty() && !fingerprint.is_empty() {
            if self.fingerprints.len() >= MAX_FINGERPRINTS
                && !self.fingerprints.contains_key(head)
                && let Some(oldest) = self.fingerprints.keys().next().cloned()
            {
                self.fingerprints.remove(&oldest);
            }
            self.fingerprints
                .insert(head.to_owned(), fingerprint.to_owned());
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    entries: BTreeMap<String, Record>,
}

fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

fn load(state_dir: &Path) -> File {
    let Ok(bytes) = std::fs::read(path_in(state_dir)) else {
        return File::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save(state_dir: &Path, mut file: File, now: i64) -> Result<(), std::io::Error> {
    file.entries
        .retain(|_, r| now.saturating_sub(r.at) <= KEEP_SECS);
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, &path)
}

#[must_use]
pub fn get(state_dir: &Path, key: &str) -> Option<Record> {
    load(state_dir).entries.remove(key)
}

/// Persists `record` under `key`.
///
/// # Errors
/// I/O error writing the state file.
pub fn put(state_dir: &Path, key: &str, record: Record) -> Result<(), std::io::Error> {
    let now = record.at;
    let mut file = load(state_dir);
    file.entries.insert(key.to_owned(), record);
    save(state_dir, file, now)
}

/// Drops the stored record for `key` (after merge or close).
///
/// # Errors
/// I/O error writing the state file.
pub fn clear(state_dir: &Path, key: &str) -> Result<(), std::io::Error> {
    let mut file = load(state_dir);
    if file.entries.remove(key).is_none() {
        return Ok(());
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    save(state_dir, file, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(id: &str, commit: &str) -> super::super::ForgeApproval {
        super::super::ForgeApproval {
            login: "alice".into(),
            commit_id: commit.into(),
            id: id.into(),
        }
    }

    #[test]
    fn review_on_a_known_head_and_diff_binds_to_that_diff() {
        let mut record = Record::new(12, 0);
        record.record_head("head", "first");
        record.bind_reviews(&[review("1", "head")], "head", "first");
        record.bind_reviews(&[review("1", "head")], "head", "second");
        assert_eq!(record.review_fingerprints["1"], "first");
    }

    #[test]
    fn review_first_seen_after_a_retarget_counts_for_no_diff() {
        // Approved H with diff A or B? The forge does not say, so neither counts.
        let mut record = Record::new(12, 0);
        record.record_head("head", "first");
        record.bind_reviews(&[review("1", "head")], "head", "second");
        assert_eq!(record.review_fingerprints["1"], UNKNOWN_DIFF);
        // A review given after Gitoodo saw the new diff binds to it.
        record.bind_reviews(
            &[review("1", "head"), review("2", "head")],
            "head",
            "second",
        );
        assert_eq!(record.review_fingerprints["1"], UNKNOWN_DIFF);
        assert_eq!(record.review_fingerprints["2"], "second");
    }

    #[test]
    fn review_before_the_first_evaluation_counts_for_no_diff() {
        // Empty history: the pull request may have been retargeted before Gitoodo looked.
        let mut record = Record::new(12, 0);
        record.bind_reviews(&[review("1", "head")], "head", "current");
        assert_eq!(record.review_fingerprints["1"], UNKNOWN_DIFF);
        record.bind_reviews(
            &[review("1", "head"), review("2", "head")],
            "head",
            "current",
        );
        assert_eq!(record.review_fingerprints["2"], "current");
    }

    #[test]
    fn review_on_an_older_commit_takes_its_last_seen_diff() {
        let mut record = Record::new(12, 0);
        record.record_head("old", "first");
        record.bind_reviews(
            &[review("1", "old"), review("2", "never-seen")],
            "head",
            "second",
        );
        assert_eq!(record.review_fingerprints["1"], "first");
        assert_eq!(record.review_fingerprints["2"], UNKNOWN_DIFF);
    }

    #[test]
    fn round_trips_head_history() {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Record::new(12, 1_000);
        rec.record_head("aaa", "fp1");
        rec.record_head("bbb", "fp2");
        put(dir.path(), "acc/o/r#1", rec.clone()).unwrap();
        assert_eq!(get(dir.path(), "acc/o/r#1"), Some(rec));
        clear(dir.path(), "acc/o/r#1").unwrap();
        assert_eq!(get(dir.path(), "acc/o/r#1"), None);
    }
}
