//! The threads behind the loop metrics and the dashboard's activity, cached per repository in
//! memory and on disk (#337). A call never waits for the forge longer than it wants to: it
//! claims the repositories whose copy is missing or stale, the reads run in the background
//! (incrementally where a copy exists, see `gitoodo_core::metrics::threads`), and every call
//! answers from what is there plus the progress.
//!
//! The disk copies live in the state folder (`metrics-threads/`, one JSON file per account and
//! repository, named by a hash). They hold issue and comment texts the user's own token read,
//! never a token or an account secret. The test access build keeps everything in memory.

use gitoodo_core::metrics::loops::Thread;
use gitoodo_core::metrics::threads::RepoThreads;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use time::OffsetDateTime;

/// Account id and repository (`owner/name`).
pub type Key = (String, String);

/// A copy younger than this is not read again.
pub const FRESH_FOR: Duration = Duration::from_secs(5 * 60);
/// A failed repository is tried again on calls after this pause.
pub const RETRY_AFTER: Duration = Duration::from_secs(5);

/// Version of the disk format; other versions are ignored and read again.
const VERSION: u32 = 1;

#[derive(Default)]
struct Slot {
    data: Option<RepoThreads>,
    /// The disk copy was looked for.
    loaded: bool,
    running: bool,
    /// The last read failed (timeout, network, server).
    failed: bool,
    refreshed: Option<Instant>,
    attempted: Option<Instant>,
}

/// How far the reads of a scope are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Repositories in scope.
    pub repos: u32,
    /// Of those: with threads to show (possibly from an older read).
    pub ready: u32,
    /// Of those: still being read.
    pub pending: u32,
    /// Repositories left out because their read failed and nothing older is there, by name.
    pub failed: Vec<String>,
}

#[derive(Deserialize)]
struct DiskCopy {
    version: u32,
    repo: String,
    data: RepoThreads,
}

#[derive(Serialize)]
struct DiskCopyRef<'a> {
    version: u32,
    repo: &'a str,
    data: &'a RepoThreads,
}

pub struct ThreadCache {
    dir: Option<PathBuf>,
    slots: Mutex<HashMap<Key, Slot>>,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl ThreadCache {
    /// `dir` holds the disk copies; `None` keeps everything in memory.
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            slots: Mutex::new(HashMap::new()),
        }
    }

    fn file(dir: &Path, key: &Key) -> PathBuf {
        let digest = Sha256::digest(format!("{}\u{0}{}", key.0, key.1).as_bytes());
        let mut name = String::with_capacity(70);
        for byte in &digest[..16] {
            let _ = write!(name, "{byte:02x}");
        }
        dir.join(format!("{name}.json"))
    }

    fn load(&self, key: &Key) -> Option<RepoThreads> {
        let text = std::fs::read(Self::file(self.dir.as_deref()?, key)).ok()?;
        let copy: DiskCopy = serde_json::from_slice(&text).ok()?;
        (copy.version == VERSION && copy.repo == key.1).then_some(copy.data)
    }

    fn store(&self, key: &Key, data: &RepoThreads) {
        let Some(dir) = self.dir.as_deref() else {
            return;
        };
        let copy = DiskCopyRef {
            version: VERSION,
            repo: &key.1,
            data,
        };
        let written = std::fs::create_dir_all(dir)
            .and_then(|()| serde_json::to_vec(&copy).map_err(std::io::Error::other))
            .and_then(|bytes| {
                let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
                std::io::Write::write_all(&mut tmp, &bytes)?;
                tmp.persist(Self::file(dir, key)).map_err(|e| e.error)?;
                Ok(())
            });
        if let Err(err) = written {
            tracing::warn!(event = "metrics_cache", result = "write_failed", error = %err, "thread cache not written");
        }
    }

    /// Marks the repositories of `keys` that need a read (none yet, too old, not reaching back
    /// to `since`) as running and returns them with their current copy. Disk copies are loaded
    /// on first sight. Running repositories and those that failed a moment ago are skipped.
    pub fn claim(
        &self,
        keys: &[Key],
        since: OffsetDateTime,
        now: Instant,
    ) -> Vec<(Key, Option<RepoThreads>)> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        let mut claimed = Vec::new();
        for key in keys {
            let slot = slots.entry(key.clone()).or_default();
            if !slot.loaded {
                slot.loaded = true;
                slot.data = self.load(key);
            }
            if slot.running {
                continue;
            }
            let covers = slot.data.as_ref().is_some_and(|d| d.since <= since);
            let fresh = covers
                && slot
                    .refreshed
                    .is_some_and(|at| now.saturating_duration_since(at) < FRESH_FOR);
            let resting = slot.failed
                && slot
                    .attempted
                    .is_some_and(|at| now.saturating_duration_since(at) < RETRY_AFTER);
            if fresh || resting {
                continue;
            }
            slot.running = true;
            slot.attempted = Some(now);
            claimed.push((key.clone(), slot.data.clone()));
        }
        claimed
    }

    /// Ends the read of `key`: `Some` replaces the copy (and writes it to disk), `None` marks
    /// a failure and keeps the older copy.
    pub fn finish(&self, key: &Key, read: Option<RepoThreads>, now: Instant) {
        {
            let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            let slot = slots.entry(key.clone()).or_default();
            slot.running = false;
            slot.failed = read.is_none();
            if let Some(data) = &read {
                slot.data = Some(data.clone());
                slot.refreshed = Some(now);
            }
        }
        if let Some(data) = &read {
            self.store(key, data);
        }
    }

    /// Repositories of `keys` still being read.
    pub fn pending(&self, keys: &[Key]) -> usize {
        let slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        keys.iter()
            .filter(|k| slots.get(*k).is_some_and(|s| s.running))
            .count()
    }

    /// The threads of `keys` touched at or after `since` that are there, and the progress.
    pub fn snapshot(&self, keys: &[Key], since: OffsetDateTime) -> (Vec<Thread>, Progress) {
        let slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        let mut threads = Vec::new();
        let mut progress = Progress {
            repos: count(keys.len()),
            ..Progress::default()
        };
        for key in keys {
            let Some(slot) = slots.get(key) else {
                continue;
            };
            if slot.running {
                progress.pending += 1;
            }
            match slot.data.as_ref().and_then(|d| d.covering(since)) {
                Some(list) => {
                    progress.ready += 1;
                    threads.extend(list);
                }
                None if slot.failed && !slot.running => progress.failed.push(key.1.clone()),
                None => {}
            }
        }
        progress.failed.sort();
        (threads, progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::metrics::loops::ThreadHead;
    use time::macros::datetime;

    const T0: OffsetDateTime = datetime!(2026-11-01 00:00 UTC);

    fn key(repo: &str) -> Key {
        ("acc".into(), repo.into())
    }

    fn copy(repo: &str, numbers: &[u64]) -> RepoThreads {
        RepoThreads {
            since: T0,
            checked: T0 + time::Duration::days(10),
            threads: numbers
                .iter()
                .map(|&number| Thread {
                    repo: repo.into(),
                    head: ThreadHead {
                        number,
                        pull: true,
                        author: "a".into(),
                        body: String::new(),
                        created_at: T0,
                        updated_at: T0 + time::Duration::days(1),
                        open: false,
                        closed_at: Some(T0 + time::Duration::days(1)),
                        merged_at: Some(T0 + time::Duration::days(1)),
                        comments: 0,
                    },
                    comments: Vec::new(),
                    unread: false,
                })
                .collect(),
        }
    }

    #[test]
    fn a_disk_copy_is_served_at_once_and_read_again_in_the_background() {
        let dir = tempfile::tempdir().expect("dir");
        let first = ThreadCache::new(Some(dir.path().to_path_buf()));
        let keys = [key("o/a")];
        let now = Instant::now();
        assert_eq!(first.claim(&keys, T0, now).len(), 1);
        first.finish(&keys[0], Some(copy("o/a", &[1, 2])), now);

        // A new start: the copy is there before any read, and a read is claimed anyway.
        let second = ThreadCache::new(Some(dir.path().to_path_buf()));
        let claimed = second.claim(&keys, T0, now);
        assert_eq!(claimed.len(), 1);
        assert_eq!(claimed[0].1.as_ref().map(|c| c.threads.len()), Some(2));
        let (threads, progress) = second.snapshot(&keys, T0);
        assert_eq!(threads.len(), 2);
        assert_eq!((progress.ready, progress.pending), (1, 1));
        // While it runs, nothing is claimed twice.
        assert!(second.claim(&keys, T0, now).is_empty());
    }

    #[test]
    fn a_fresh_copy_is_not_read_again_until_it_ages() {
        let cache = ThreadCache::new(None);
        let keys = [key("o/a")];
        let now = Instant::now();
        cache.claim(&keys, T0, now);
        cache.finish(&keys[0], Some(copy("o/a", &[1])), now);
        assert!(
            cache
                .claim(&keys, T0, now + Duration::from_secs(60))
                .is_empty()
        );
        // Asking further back than the copy reaches reads again.
        assert_eq!(
            cache
                .claim(
                    &keys,
                    T0 - time::Duration::days(1),
                    now + Duration::from_secs(60)
                )
                .len(),
            1
        );
        cache.finish(&keys[0], Some(copy("o/a", &[1])), now);
        assert_eq!(cache.claim(&keys, T0, now + FRESH_FOR).len(), 1);
    }

    #[test]
    fn a_failed_repository_is_left_out_and_retried_after_a_pause() {
        let cache = ThreadCache::new(None);
        let keys = [key("o/a"), key("o/b"), key("o/c")];
        let now = Instant::now();
        assert_eq!(cache.claim(&keys, T0, now).len(), 3);
        cache.finish(&keys[0], Some(copy("o/a", &[1, 2])), now);
        cache.finish(&keys[1], None, now);
        let (threads, progress) = cache.snapshot(&keys, T0);
        assert_eq!(threads.len(), 2);
        assert_eq!(
            progress,
            Progress {
                repos: 3,
                ready: 1,
                pending: 1,
                failed: vec!["o/b".into()],
            }
        );
        assert_eq!(cache.pending(&keys), 1);
        assert!(cache.claim(&keys[1..2], T0, now).is_empty());
        assert_eq!(cache.claim(&keys[1..2], T0, now + RETRY_AFTER).len(), 1);
    }

    #[test]
    fn a_failed_refresh_keeps_the_older_copy() {
        let cache = ThreadCache::new(None);
        let keys = [key("o/a")];
        let now = Instant::now();
        cache.claim(&keys, T0, now);
        cache.finish(&keys[0], Some(copy("o/a", &[1])), now);
        cache.claim(&keys, T0, now + FRESH_FOR);
        cache.finish(&keys[0], None, now + FRESH_FOR);
        let (threads, progress) = cache.snapshot(&keys, T0);
        assert_eq!(threads.len(), 1);
        assert!(progress.failed.is_empty());
    }

    #[test]
    fn a_damaged_or_foreign_disk_copy_is_ignored() {
        let dir = tempfile::tempdir().expect("dir");
        let keys = [key("o/a")];
        std::fs::write(ThreadCache::file(dir.path(), &keys[0]), b"{not json").expect("write");
        let cache = ThreadCache::new(Some(dir.path().to_path_buf()));
        let claimed = cache.claim(&keys, T0, Instant::now());
        assert!(claimed[0].1.is_none());
    }
}
