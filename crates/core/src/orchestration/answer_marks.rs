//! Which comments can no longer end a wait (`needs-human`).
//!
//! The answer detection and the intake end a wait when the last comment a person wrote answers
//! the issue's questions. Without memory, an answer that already ended one wait ended every later
//! one as well: the dispatcher flags `needs-human` after a merge conflict, the classifier finds
//! the old answer, puts the issue back to `ready`, the next worker hits the same conflict, and
//! the loop runs until someone notices.
//!
//! The mark of an issue is the id of the newest comment that cannot end a wait any more; only a
//! person's comment with a higher id can. It is raised
//! - when a wait ends on an answer: every person's comment up to then is used (each answer acts
//!   once), and
//! - when `needs-human` is set by the dispatcher or a worker ([`raised_at`]): what a person wrote
//!   before is older than the new wait.
//!
//! The marks live in `answer-marks.json` in the classifier's state folder, so a restart of the
//! classifier or the dispatcher changes nothing. Comment ids grow with time on every supported
//! forge (Forgejo, Gitea, GitHub, GitLab), so "newer" is "higher id". The file holds issue keys
//! and comment ids only, never a text or a token.

use crate::model::Comment;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "answer-marks.json";
/// Issues kept at most; beyond, the lowest marks (the oldest answers) go first.
const MAX_ISSUES: usize = 20_000;

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    /// Issue key (`account/owner/repo#n`) -> the mark.
    #[serde(default)]
    issues: BTreeMap<String, u64>,
}

fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

fn load_file(state_dir: &Path) -> File {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The mark of `key`; `None` without a state folder or before the first mark.
#[must_use]
pub fn mark(state_dir: Option<&Path>, key: &str) -> Option<u64> {
    load_file(state_dir?).issues.get(key).copied()
}

/// Raises the mark of `key` to `id`; a lower `id` leaves it. Without a state folder nothing is
/// kept (tests, one-off commands).
///
/// # Errors
/// The file cannot be written.
pub fn raise(state_dir: Option<&Path>, key: &str, id: u64) -> Result<(), String> {
    let Some(state_dir) = state_dir else {
        return Ok(());
    };
    // The classifier reconciles several repositories at once (#1422): one file, one writer.
    static FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut file = load_file(state_dir);
    if file.issues.get(key).is_some_and(|m| *m >= id) {
        return Ok(());
    }
    file.issues.insert(key.to_owned(), id);
    while file.issues.len() > MAX_ISSUES {
        let Some(lowest) = file
            .issues
            .iter()
            .min_by_key(|(_, m)| **m)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        file.issues.remove(&lowest);
    }
    let bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    crate::store::fsutil::write_atomic(&path_in(state_dir), &bytes).map_err(|e| e.to_string())
}

/// Whether the comment `id` may still end a wait under `mark`.
#[must_use]
pub fn fresh(mark: Option<u64>, id: u64) -> bool {
    mark.is_none_or(|m| id > m)
}

/// The newest comment a person wrote (Gitoodo's own skipped), the one a wait ends on.
#[must_use]
pub fn newest_by_a_person(comments: &[Comment]) -> Option<u64> {
    comments
        .iter()
        .filter(|c| !crate::authorship::is_automated(&c.body))
        .map(|c| c.id)
        .max()
}

/// The mark a new `needs-human` sets: the newest comment a person wrote before it. When Gitoodo's
/// newest comment is a question card (a worker asks, then flags), a person's reply after that
/// card answers it and stays fresh: the flag may arrive late, after retries.
#[must_use]
pub fn raised_at(comments: &[Comment]) -> Option<u64> {
    let upto = comments
        .iter()
        .rposition(|c| crate::authorship::is_automated(&c.body))
        .filter(|at| !crate::question::parse_questions(&comments[*at].body).is_empty())
        .unwrap_or(comments.len());
    newest_by_a_person(&comments[..upto])
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    fn by(id: u64, body: &str) -> Comment {
        Comment {
            id,
            author: "me".into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    const CARD: &str = "<!-- gitoodo:questions v2 id=\"q\" kind=\"worker\" -->\n@me **me**\n1. Go? (yes/no)\n<!-- /gitoodo:questions -->";
    const LEASE: &str = "<!-- gitoodo:lease v1\n{}\n-->\nWorker: w";

    #[test]
    fn marks_only_rise_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let state = Some(dir.path());
        assert_eq!(mark(state, "a/o/r#1"), None);
        raise(state, "a/o/r#1", 7).unwrap();
        raise(state, "a/o/r#1", 5).unwrap();
        // A new process reads the same file.
        assert_eq!(mark(Some(dir.path()), "a/o/r#1"), Some(7));
        assert_eq!(mark(state, "a/o/r#2"), None);
        assert!(!fresh(Some(7), 7) && fresh(Some(7), 8) && fresh(None, 1));
        // Without a state folder nothing is kept.
        raise(None, "a/o/r#1", 9).unwrap();
        assert_eq!(mark(None, "a/o/r#1"), None);
    }

    #[test]
    fn gitoodo_comments_never_set_or_end_a_wait() {
        let comments = [by(1, CARD), by(2, "1 yes"), by(3, LEASE)];
        assert_eq!(newest_by_a_person(&comments), Some(2));
        // A flag after the worker's lease: the answer before it is used.
        assert_eq!(raised_at(&comments), Some(2));
        // A flag after the worker's own card: the reply to that card stays fresh.
        let asked = [by(1, "Note."), by(2, CARD), by(3, "1 yes")];
        assert_eq!(raised_at(&asked), Some(1));
        // A remark after the lease is older than the flag.
        let remark = [by(1, LEASE), by(2, "Please run the tests elsewhere.")];
        assert_eq!(raised_at(&remark), Some(2));
        assert_eq!(raised_at(&[by(1, LEASE)]), None);
    }
}
