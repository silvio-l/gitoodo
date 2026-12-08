//! One order for the pull requests that wait for the merge: the merge round goes
//! through them in it, a free review slot goes to the first of them that wants one, and a free
//! update turn of a repository goes to the first of them that is behind. Before, all three were
//! first come, first served, so a `priority:p0` pull request could wait behind several of
//! `priority:p3`.
//!
//! The order ([`order_key`]):
//! 1. the issue's priority (`priority:p0` first, [`catalog::issue_priority`]), lifted one step
//!    for every [`AGE_STEP_SECS`] the pull request waits already, so a stream of urgent work
//!    never starves an old pull request of low priority;
//! 2. the repository's weight (`repos[].weight`: high, normal, low; the units of
//!    [`fair::units`]);
//! 3. the waiting time (the longest waiting first);
//! 4. the key.
//!
//! The same module carries why a pull request waits right now ([`PrWait`]): the dispatcher
//! writes it to [`FILE_NAME`] after each merge round and the classifier hands it to the app with
//! the read model (`LinkedPull::wait`).
//!
//! [`catalog::issue_priority`]: crate::orchestration::catalog::issue_priority

use super::fair;
use crate::orchestration::config::RepoWeight;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How long a pull request waits for its priority to count one step higher (the age boost): a
/// `priority:p3` pull request waiting for 18 hours ranks like a fresh `priority:p0` one.
pub const AGE_STEP_SECS: i64 = 6 * 3600;

/// A waiting pull request as the order sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rank {
    /// The issue's priority: 0 for `priority:p0` (the highest) to 3.
    pub priority: u32,
    /// The repository's weight.
    pub weight: RepoWeight,
    /// Unix seconds since it waits for its merge.
    pub since: i64,
    /// The issue's key (`<account>/<owner/repo>#<n>`), the last tiebreak.
    pub key: String,
}

/// What [`order_key`] compares; smaller goes first.
pub type OrderKey = (u32, Reverse<u32>, i64, String);

/// The order of `rank` at `now`: the priority with the age boost, the higher weight, the longer
/// wait, the key.
#[must_use]
pub fn order_key(rank: &Rank, now: i64) -> OrderKey {
    let steps = now.saturating_sub(rank.since).max(0) / AGE_STEP_SECS;
    let priority = rank
        .priority
        .saturating_sub(u32::try_from(steps).unwrap_or(u32::MAX));
    (
        priority,
        Reverse(fair::units(rank.weight)),
        rank.since,
        rank.key.clone(),
    )
}

/// Whether `a` goes before `b` at `now`.
#[must_use]
pub fn before(a: &Rank, b: &Rank, now: i64) -> bool {
    order_key(a, now) < order_key(b, now)
}

/// Sorts `items` into the order at `now`, `rank` naming each one's place.
pub fn sort<T>(items: &mut [T], now: i64, rank: impl Fn(&T) -> Rank) {
    items.sort_by_cached_key(|item| order_key(&rank(item), now));
}

/// Whether `own` may take one of `free` places that `others` want too: fewer of them than
/// there are places go before it.
#[must_use]
pub fn may_take<'a>(
    own: &Rank,
    others: impl IntoIterator<Item = &'a Rank>,
    free: u32,
    now: i64,
) -> bool {
    let ahead = others
        .into_iter()
        .filter(|o| o.key != own.key && before(o, own, now))
        .count();
    u32::try_from(ahead).unwrap_or(u32::MAX) < free
}

/// File of the current waits in the dispatcher's state folder.
pub const FILE_NAME: &str = "pr-waits.json";

/// Why a pull request waits for its merge right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Gitoodo's own review wants to start and waits for a free slot (or a reviewing agent with
    /// room).
    ReviewSlot,
    /// Gitoodo's own review runs.
    ReviewRunning,
    /// Behind its base; another pull request of the repository updates first (`behind` names it).
    UpdateTurn,
    /// The worker machine that holds its branch does not answer for the update.
    Host,
    /// A person's approval (the repository's approval policy, a changed promise, or a review
    /// that must pass).
    Approval,
    /// Its checks run.
    Checks,
    /// It conflicts with its base.
    Conflicts,
}

/// A pull request's current wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrWait {
    pub reason: Reason,
    /// [`Reason::UpdateTurn`]: the issue number whose pull request holds the turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u64>,
    /// Unix seconds since this reason holds.
    pub since: i64,
}

/// The current waits by pull request (`control::pull_key`).
pub type Waits = BTreeMap<String, PrWait>;

/// The file in `state_dir`.
#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Reads the file; a missing or broken one means nothing waits.
#[must_use]
pub fn load(state_dir: &Path) -> Waits {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Writes the file atomically (temp file, rename).
///
/// # Errors
/// The file cannot be written.
pub fn save(state_dir: &Path, waits: &Waits) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(waits).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// Folds the waits of this round (`current`: reason and holder by pull request) into the
/// recorded ones at `now`: an unchanged reason keeps its start, pull requests no longer waiting
/// go. Returns the new waits and the keys whose reason is new or changed (for the log).
#[must_use]
pub fn advance(
    previous: &Waits,
    current: &BTreeMap<String, (Reason, Option<u64>)>,
    now: i64,
) -> (Waits, Vec<String>) {
    let mut next = Waits::new();
    let mut changed = Vec::new();
    for (key, &(reason, behind)) in current {
        let since = match previous.get(key) {
            Some(old) if old.reason == reason && old.behind == behind => old.since,
            _ => {
                changed.push(key.clone());
                now
            }
        };
        next.insert(
            key.clone(),
            PrWait {
                reason,
                behind,
                since,
            },
        );
    }
    (next, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(key: &str, priority: u32, weight: RepoWeight, since: i64) -> Rank {
        Rank {
            priority,
            weight,
            since,
            key: key.to_owned(),
        }
    }

    #[test]
    fn priority_then_weight_then_waiting_time_then_key() {
        let now = 1_000;
        let mut list = vec![
            rank("a/o/r#4", 3, RepoWeight::High, 10),
            rank("a/o/r#3", 1, RepoWeight::Low, 20),
            rank("a/o/r#2", 1, RepoWeight::High, 900),
            rank("a/o/r#1", 0, RepoWeight::Low, 990),
            rank("a/o/r#6", 1, RepoWeight::Low, 20),
            rank("a/o/r#5", 1, RepoWeight::Low, 5),
        ];
        sort(&mut list, now, Clone::clone);
        let keys: Vec<&str> = list.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "a/o/r#1", // p0 beats everything, also the newest and the lowest weight
                "a/o/r#2", // p1 of a high-weight repository
                "a/o/r#5", // p1 low, waits longest
                "a/o/r#3", // p1 low, same wait: the key
                "a/o/r#6", "a/o/r#4", // p3 last although it waits longest
            ]
        );
    }

    #[test]
    fn the_insertion_order_does_not_decide() {
        // Regression: the merge round went through the list as it was filled.
        let now = 100;
        let first_come = rank("a/o/r#1", 3, RepoWeight::Normal, 0);
        let urgent = rank("a/o/r#2", 0, RepoWeight::Normal, 50);
        let mut list = vec![first_come.clone(), urgent.clone()];
        sort(&mut list, now, Clone::clone);
        assert_eq!(list, [urgent, first_come]);
    }

    #[test]
    fn a_long_wait_lifts_the_priority_step_by_step() {
        let since = 0;
        let old = rank("a/o/r#1", 3, RepoWeight::Normal, since);
        let fresh_p1 = |now| rank("a/o/r#2", 1, RepoWeight::Normal, now);
        assert!(before(&fresh_p1(10), &old, 10), "p1 first at the start");
        let now = 2 * AGE_STEP_SECS;
        assert!(
            before(&old, &fresh_p1(now), now),
            "two steps up: like p1, and it waits longer"
        );
        let p0 = rank("a/o/r#3", 0, RepoWeight::Normal, 3 * AGE_STEP_SECS);
        assert!(before(&old, &p0, 3 * AGE_STEP_SECS), "never starves");
    }

    #[test]
    fn a_place_goes_to_the_best_ranked_that_wants_one() {
        let now = 100;
        let low = rank("a/o/r#1", 3, RepoWeight::Normal, 0);
        let high = rank("a/o/r#2", 0, RepoWeight::Normal, 90);
        let others = [low.clone(), high.clone()];
        assert!(!may_take(&low, &others, 1, now), "p0 wants the one place");
        assert!(may_take(&high, &others, 1, now));
        assert!(may_take(&low, &others, 2, now), "two places: both");
        assert!(!may_take(&high, &others, 0, now), "no place at all");
    }

    #[test]
    fn a_wait_keeps_its_start_until_its_reason_changes() {
        let mut current = BTreeMap::new();
        current.insert("a/o/r#7".to_owned(), (Reason::Checks, None));
        let (waits, changed) = advance(&Waits::new(), &current, 10);
        assert_eq!(changed, ["a/o/r#7"]);
        assert_eq!(waits["a/o/r#7"].since, 10);
        let (same, changed) = advance(&waits, &current, 20);
        assert!(changed.is_empty());
        assert_eq!(same["a/o/r#7"].since, 10);
        current.insert("a/o/r#7".to_owned(), (Reason::UpdateTurn, Some(3)));
        let (moved, changed) = advance(&same, &current, 30);
        assert_eq!(changed, ["a/o/r#7"]);
        assert_eq!(moved["a/o/r#7"].since, 30);
        assert_eq!(moved["a/o/r#7"].behind, Some(3));
        let (gone, _) = advance(&moved, &BTreeMap::new(), 40);
        assert!(gone.is_empty());
    }

    #[test]
    fn the_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let mut waits = Waits::new();
        waits.insert(
            "a/o/r#7".into(),
            PrWait {
                reason: Reason::UpdateTurn,
                behind: Some(3),
                since: 5,
            },
        );
        save(dir.path(), &waits).unwrap();
        assert_eq!(load(dir.path()), waits);
        let text = std::fs::read_to_string(path_in(dir.path())).unwrap();
        assert!(text.contains("\"update_turn\""), "{text}");
    }
}
