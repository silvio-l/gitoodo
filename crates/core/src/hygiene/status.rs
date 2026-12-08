//! What the app shows of the hygiene (#771) and what the user asks for. The dispatcher writes
//! `<state dir>/hygiene.json` after every reconcile round; the app reads it (status window:
//! "Cleaned up" or "N leftovers", board: the leftovers) and queues the user's decisions in
//! `<state dir>/hygiene-requests.json`, which the dispatcher works off within seconds.

use super::plan::Why;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "hygiene.json";
pub const REQUESTS_FILE: &str = "hygiene-requests.json";

/// A worktree or branch that holds work Gitoodo will not delete on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leftover {
    /// Stable id for actions: the worktree path, or `<checkout>#<branch>`.
    pub id: String,
    /// `local` or the satellite's name.
    pub host: String,
    /// Issue key `<account>/<owner/repo>#<n>`, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub checkout: String,
    pub reason: Why,
    /// Commits neither pushed nor merged.
    pub commits: u32,
    /// Uncommitted files.
    pub dirty: bool,
    /// Unix seconds since it is reported.
    pub since: i64,
    /// "Push as backup branch" is possible; Gitoodo does it by itself after
    /// [`AUTO_BACKUP_SECS`].
    pub can_backup: bool,
    /// Why it cannot be saved as a backup branch (or why the last try failed); then it stays
    /// for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Blocked>,
    /// Size on disk of an orphan folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Files of an orphan folder saved nowhere (neither build output nor on the remote).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved_files: Option<u32>,
}

/// Why a leftover cannot be saved as a backup branch, so it stays for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    /// An orphan folder that was never a git folder (no `.git` in it).
    NotGit,
    /// An orphan folder whose contents cannot be read.
    Unreadable,
    /// The repository it belongs to is not found or not one of Gitoodo's any more.
    RepoUnknown,
    /// A worktree on no branch.
    NoBranch,
    /// The last backup failed (commit or push refused); tried again every round.
    Failed,
}

impl Leftover {
    /// Marks it as not savable for `why`; only a failed try keeps the backup possible.
    pub fn block(&mut self, why: Blocked) {
        self.blocked = Some(why);
        self.can_backup = why == Blocked::Failed;
    }
}

/// The disk guard's last reading of the worktree root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskState {
    pub free_bytes: u64,
    pub total_bytes: u64,
    /// Below this no worker starts.
    pub min_free_bytes: u64,
    pub low: bool,
}

/// A large unlinked file still held by a process on this host. One entry per file and holder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlinkedFile {
    pub pid: u32,
    pub process: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

/// `hygiene.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HygieneStatus {
    /// Unix seconds of the last reconcile round; 0 before the first.
    pub checked_at: i64,
    /// Worktrees and branches removed in the last round.
    pub removed: u32,
    /// Remote branches deleted in the last remote round.
    pub remote_deleted: u32,
    pub leftovers: Vec<Leftover>,
    pub disk: Option<DiskState>,
    /// Findings of the last pressure pass per host (`local` or the satellite name).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub unlinked_files: BTreeMap<String, Vec<UnlinkedFile>>,
    /// Errors of the last round (token-free, one line each).
    pub errors: Vec<String>,
    /// Leftovers Gitoodo saved by itself as backup branches (#873), newest first, at most
    /// [`SAVED_KEPT`].
    pub saved: Vec<Saved>,
}

/// A leftover pushed as a backup branch and removed without the user (#873).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// Issue key `<account>/<owner/repo>#<n>`, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    /// The backup branch on the forge.
    pub branch: String,
    /// Unix seconds.
    pub at: i64,
}

/// How many saved leftovers the status keeps.
pub const SAVED_KEPT: usize = 20;

/// How long a leftover with unsaved work waits before Gitoodo saves it itself (#873): long
/// enough for a worker restart or a quick look, short enough that nothing piles up.
pub const AUTO_BACKUP_SECS: i64 = 60 * 60;

impl HygieneStatus {
    #[must_use]
    pub fn path_in(state_dir: &Path) -> PathBuf {
        state_dir.join(FILE_NAME)
    }

    /// Reads the file; a missing or broken one is the empty status.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read(Self::path_in(state_dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        write(&Self::path_in(state_dir), self)
    }

    /// Keeps the first-reported time of leftovers that were already known.
    pub fn carry_since(&mut self, previous: &Self) {
        for item in &mut self.leftovers {
            if let Some(old) = previous
                .leftovers
                .iter()
                .find(|o| o.id == item.id && o.host == item.host)
            {
                item.since = old.since;
                // A failed backup stays visible until one goes through or another reason shows.
                if item.blocked.is_none() && old.blocked == Some(Blocked::Failed) {
                    item.block(Blocked::Failed);
                }
            }
        }
    }

    /// Leftovers that can be saved as a backup branch and were reported at least
    /// [`AUTO_BACKUP_SECS`] ago (#873), on this host and on satellites (#886).
    #[must_use]
    pub fn due_for_backup(&self, now: i64) -> Vec<&Leftover> {
        self.leftovers
            .iter()
            .filter(|l| l.can_backup)
            .filter(|l| now.saturating_sub(l.since) >= AUTO_BACKUP_SECS)
            .collect()
    }

    /// Records a saved leftover; keeps the newest [`SAVED_KEPT`].
    pub fn record_saved(&mut self, saved: Saved) {
        self.saved.insert(0, saved);
        self.saved.truncate(SAVED_KEPT);
    }

    /// Leftovers reported longer than `days` ago (auto-expiry; `0` is off).
    #[must_use]
    pub fn expired(&self, now: i64, days: u32) -> Vec<&Leftover> {
        if days == 0 {
            return Vec::new();
        }
        let limit = i64::from(days) * 86_400;
        self.leftovers
            .iter()
            .filter(|l| now.saturating_sub(l.since) >= limit)
            .collect()
    }
}

/// What the user decided about a leftover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftoverAction {
    /// "Verwerfen": remove worktree and branch.
    Discard,
    /// "Push as backup branch and remove".
    Backup,
    /// "Clean up now": a reconcile round right away (`id` and `host` empty), e.g. when the
    /// disk guard holds workers back.
    Reconcile,
    /// "Remove build output" (#971, `id` and `host` empty): the git-ignored folders of Gitoodo's
    /// worktrees in which no worker runs.
    BuildOutput,
    /// "Remove" for a worker machine's suggestion (#1680; `id` the suggestion's, `host` the
    /// machine): the person confirmed it, the machine checks it once more and removes it.
    Suggestion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub host: String,
    pub action: LeftoverAction,
    /// Unix seconds it was queued.
    pub at: i64,
}

fn requests_path(state_dir: &Path) -> PathBuf {
    state_dir.join(REQUESTS_FILE)
}

/// Writes `value` as JSON, atomically (also the satellite's remembered scope).
///
/// # Errors
/// Not serialisable or not writable.
pub fn write<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    crate::store::fsutil::write_atomic(path, &bytes)
        .map_err(|e| std::io::Error::other(e.to_string()))
}

/// Queues a decision; a second one for the same leftover replaces the first.
///
/// # Errors
/// The file cannot be written.
pub fn queue(state_dir: &Path, request: Request) -> std::io::Result<()> {
    let mut list: Vec<Request> = std::fs::read(requests_path(state_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    list.retain(|r| !(r.id == request.id && r.host == request.host));
    list.push(request);
    write(&requests_path(state_dir), &list)
}

/// The queued decisions, without taking them (the Storage page shows a waiting request).
#[must_use]
pub fn pending(state_dir: &Path) -> Vec<Request> {
    std::fs::read(requests_path(state_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Whether a request waits for [`take`] (a cheap look, no read).
#[must_use]
pub fn has_requests(state_dir: &Path) -> bool {
    requests_path(state_dir).exists()
}

/// Takes all queued decisions (the file is moved aside first, so a decision queued meanwhile
/// lands in a new file and is taken next time).
#[must_use]
pub fn take(state_dir: &Path) -> Vec<Request> {
    let path = requests_path(state_dir);
    let taking = state_dir.join(format!("{REQUESTS_FILE}.taking"));
    if std::fs::rename(&path, &taking).is_err() {
        return Vec::new();
    }
    let list = std::fs::read(&taking)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let _ = std::fs::remove_file(&taking);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leftover(id: &str, since: i64) -> Leftover {
        Leftover {
            id: id.into(),
            host: "local".into(),
            issue: None,
            repo: None,
            number: None,
            branch: None,
            path: None,
            checkout: "/c".into(),
            reason: Why::Unsaved,
            commits: 1,
            dirty: false,
            since,
            can_backup: true,
            blocked: None,
            bytes: None,
            unsaved_files: None,
        }
    }

    #[test]
    fn since_is_carried_and_expiry_is_optional() {
        let old = HygieneStatus {
            leftovers: vec![leftover("a", 10)],
            ..HygieneStatus::default()
        };
        let mut new = HygieneStatus {
            leftovers: vec![leftover("a", 500), leftover("b", 500)],
            ..HygieneStatus::default()
        };
        new.carry_since(&old);
        assert_eq!(new.leftovers[0].since, 10);
        // A failed backup is carried and stays due; any other reason is the scan's own.
        let mut failed = HygieneStatus {
            leftovers: vec![leftover("a", 10)],
            ..HygieneStatus::default()
        };
        failed.leftovers[0].block(Blocked::Failed);
        let mut again = HygieneStatus {
            leftovers: vec![leftover("a", 900)],
            ..HygieneStatus::default()
        };
        again.carry_since(&failed);
        assert_eq!(again.leftovers[0].blocked, Some(Blocked::Failed));
        assert!(again.leftovers[0].can_backup);
        assert_eq!(again.due_for_backup(10 + AUTO_BACKUP_SECS).len(), 1);
        assert_eq!(new.leftovers[1].since, 500);
        assert!(new.expired(10 + 86_400, 0).is_empty());
        let gone = new.expired(10 + 86_400, 1);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].id, "a");
    }

    #[test]
    fn old_leftovers_that_can_be_backed_up_are_saved_automatically_on_every_host() {
        let mut remote = leftover("r", 0);
        remote.host = "ubu".into();
        let mut no_branch = leftover("n", 0);
        no_branch.block(Blocked::NoBranch);
        let status = HygieneStatus {
            leftovers: vec![leftover("old", 0), leftover("new", 100), remote, no_branch],
            ..HygieneStatus::default()
        };
        let due = status.due_for_backup(AUTO_BACKUP_SECS);
        assert_eq!(
            due.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
            ["old", "r"]
        );
        let mut status = status;
        for n in 0..25 {
            status.record_saved(Saved {
                issue: None,
                branch: format!("b{n}"),
                at: n,
            });
        }
        assert_eq!(status.saved.len(), SAVED_KEPT);
        assert_eq!(status.saved[0].branch, "b24");
    }

    #[test]
    fn requests_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let request = |action| Request {
            id: "/w/app/7".into(),
            host: "local".into(),
            action,
            at: 1,
        };
        assert!(!has_requests(dir.path()));
        queue(dir.path(), request(LeftoverAction::Discard)).unwrap();
        queue(dir.path(), request(LeftoverAction::Backup)).unwrap();
        assert!(has_requests(dir.path()));
        let taken = take(dir.path());
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].action, LeftoverAction::Backup);
        assert!(!has_requests(dir.path()));
        assert!(take(dir.path()).is_empty());
        let status = HygieneStatus {
            checked_at: 5,
            leftovers: vec![leftover("x", 1)],
            ..HygieneStatus::default()
        };
        status.save(dir.path()).unwrap();
        assert_eq!(HygieneStatus::load(dir.path()), status);
    }
}
