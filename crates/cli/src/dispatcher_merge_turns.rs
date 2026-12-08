//! One branch update at a time per repository (#2049).
//!
//! A pull request behind its base is updated and waits for its checks again before it merges
//! (`Dispatcher::update_behind`). With several pull requests of one repository waiting at once,
//! each merge put every other one behind again: all of them updated in parallel, ran their
//! checks, one merged and the rest were behind once more. After [`super::MAX_BRANCH_UPDATES`]
//! such rounds a pull request stalled with `base_moving`, and a stall cost about two hours until
//! the issue merged after all (78 of them in one day of the dispatcher log, the largest part of
//! the lead time beside the queue).
//!
//! The turn makes it a merge train: one pull request of a repository that has to update takes
//! the turn, updates and waits for its checks; the others that are behind wait without an
//! update and without using up their updates or merge attempts, until the holder merged, settled
//! otherwise or held it for [`TURN_HOLD`]. Pull requests that are not behind merge as before.
//!
//! A free turn goes to the first of the pull requests of the repository that wait for it, in the
//! order of [`pr_queue`] (priority, repository weight, waiting time, key), not to the first that
//! asks: one that asks while a better ranked one waits for the turn waits too. A holder past
//! [`TURN_HOLD`] hands the turn to the others that wait and comes after all of them until one
//! took it, so the hold limit also holds against a holder of the highest priority. A waiting pull
//! request that stops asking (no longer behind, held by another step) drops out after
//! [`WAITER_STALE`].

use gitoodo_core::orchestration::dispatch::pr_queue::{self, Rank};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Longest time one pull request holds its repository's turn: checks that never finish must not
/// hold up the others of the repository for longer.
pub(super) const TURN_HOLD: Duration = Duration::from_secs(45 * 60);

/// How long a pull request counts as waiting for the turn after it last asked.
pub(super) const WAITER_STALE: Duration = Duration::from_secs(5 * 60);

/// What a pull request that is behind its base may do now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Turn {
    /// Update the branch: the turn is (now) this pull request's.
    Update,
    /// Wait: another pull request of the repository holds the turn or comes first for it.
    /// `first` is set the first time this pull request waits for that one, so the log names it
    /// once.
    Wait { holder: String, first: bool },
}

type Slot = (String, String);

/// The holders of the update turns, by `(account, repo)`.
#[derive(Debug, Default)]
pub(super) struct MergeTurns {
    held: HashMap<Slot, (String, Instant)>,
    /// The pull requests that asked for the turn and wait for it, with their rank and last ask.
    waiters: HashMap<Slot, HashMap<String, (Rank, Instant)>>,
    /// The holder that handed its turn on after [`TURN_HOLD`]: it comes after every other
    /// waiting pull request until one of them took the turn.
    yielded: HashMap<Slot, String>,
    /// The holder each waiting issue was last told about.
    told: HashMap<String, String>,
}

impl MergeTurns {
    /// Whether the pull request ranked `rank` (keyed by its issue) of `repo` (`(account, repo)`)
    /// may update its branch at `at` (monotonic, unix seconds). A holder that `alive` no longer
    /// knows (settled, dropped) gives the turn up, one that held it for [`TURN_HOLD`] gives it to
    /// the others. A free turn goes to the best ranked of those that wait for it. Taking the turn
    /// is part of the answer [`Turn::Update`].
    pub(super) fn ask(
        &mut self,
        repo: (&str, &str),
        rank: &Rank,
        at: (Instant, i64),
        alive: impl Fn(&str) -> bool,
    ) -> Turn {
        let (now, now_secs) = at;
        let key = rank.key.as_str();
        let slot = (repo.0.to_owned(), repo.1.to_owned());
        let waiters = self.waiters.entry(slot.clone()).or_default();
        waiters.retain(|k, (_, asked)| {
            k != key && alive(k) && now.saturating_duration_since(*asked) < WAITER_STALE
        });
        let yielded = self.yielded.get(&slot).cloned();
        let best_waiter = |except: Option<&str>| {
            waiters
                .values()
                .map(|(other, _)| other)
                .filter(|other| Some(other.key.as_str()) != except)
                .min_by_key(|other| pr_queue::order_key(other, now_secs))
                .map(|other| other.key.clone())
        };
        let holder = self
            .held
            .get(&slot)
            .filter(|(holder, _)| alive(holder))
            .map(|(holder, since)| (holder.clone(), now.saturating_duration_since(*since)));
        let (wait_for, hand_on) = match holder {
            Some((holder, took)) if holder != key && took < TURN_HOLD => (Some(holder), false),
            Some((_, took)) if took < TURN_HOLD => (None, false),
            // Its own turn past the hold: the others that wait come first.
            Some((holder, _)) if holder == key => (best_waiter(None), true),
            // Free: the best ranked of those that wait, the one that handed its turn on last.
            _ => {
                let best = best_waiter(yielded.as_deref());
                let first = if yielded.as_deref() == Some(key) {
                    best
                } else {
                    best.filter(|best| {
                        waiters
                            .get(best)
                            .is_some_and(|(other, _)| pr_queue::before(other, rank, now_secs))
                    })
                };
                (first, false)
            }
        };
        if let Some(holder) = wait_for {
            if hand_on {
                self.held.remove(&slot);
                self.yielded.insert(slot, key.to_owned());
            }
            waiters.insert(key.to_owned(), (rank.clone(), now));
            let first = self.told.get(key) != Some(&holder);
            self.told.insert(key.to_owned(), holder.clone());
            return Turn::Wait { holder, first };
        }
        self.told.remove(key);
        // The holder keeps its original start: updating again does not extend its hold.
        match self.held.get(&slot) {
            Some((holder, _)) if holder == key => {}
            _ => {
                self.held.insert(slot.clone(), (key.to_owned(), now));
                self.yielded.remove(&slot);
            }
        }
        Turn::Update
    }

    /// Issue `key` no longer waits for a merge (merged, stalled, handed to a person): its turn
    /// goes, so the next pull request of its repository updates in the next round.
    pub(super) fn release(&mut self, key: &str) {
        self.held.retain(|_, (holder, _)| holder != key);
        for waiters in self.waiters.values_mut() {
            waiters.remove(key);
        }
        self.yielded.retain(|_, holder| holder != key);
        self.told.remove(key);
    }
}

/// A rank of plain priority for tests: `priority:p2`, normal weight, waiting since 0.
#[cfg(test)]
pub(super) fn plain(key: &str) -> Rank {
    Rank {
        priority: 2,
        weight: gitoodo_core::orchestration::config::RepoWeight::Normal,
        since: 0,
        key: key.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::orchestration::config::RepoWeight;

    const REPO: (&str, &str) = ("a", "o/r");

    fn at(now: Instant) -> (Instant, i64) {
        (now, 100)
    }

    #[test]
    fn the_first_behind_pull_updates_and_the_others_wait_for_it() {
        let mut turns = MergeTurns::default();
        let now = Instant::now();
        let alive = |_: &str| true;
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#1"), at(now), alive),
            Turn::Update
        );
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#2"), at(now), alive),
            Turn::Wait {
                holder: "a/o/r#1".into(),
                first: true
            }
        );
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#2"), at(now), alive),
            Turn::Wait {
                holder: "a/o/r#1".into(),
                first: false
            },
            "named in the log once"
        );
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#1"), at(now), alive),
            Turn::Update,
            "the holder updates again when the base moved on once more"
        );
        assert_eq!(
            turns.ask(("a", "o/other"), &plain("a/o/other#1"), at(now), alive),
            Turn::Update,
            "another repository has a turn of its own"
        );
    }

    #[test]
    fn a_released_turn_goes_to_the_next_pull_request() {
        let mut turns = MergeTurns::default();
        let now = Instant::now();
        let alive = |_: &str| true;
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#1"), at(now), alive),
            Turn::Update
        );
        assert!(matches!(
            turns.ask(REPO, &plain("a/o/r#2"), at(now), alive),
            Turn::Wait { .. }
        ));
        turns.release("a/o/r#1");
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#2"), at(now), alive),
            Turn::Update
        );
        assert!(matches!(
            turns.ask(REPO, &plain("a/o/r#3"), at(now), alive),
            Turn::Wait { holder, first: true } if holder == "a/o/r#2"
        ));
    }

    #[test]
    fn a_gone_or_overlong_holder_loses_the_turn() {
        let mut turns = MergeTurns::default();
        let now = Instant::now();
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#1"), at(now), |_| true),
            Turn::Update
        );
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#2"), at(now), |k| k != "a/o/r#1"),
            Turn::Update,
            "a holder the dispatcher no longer waits for"
        );
        let later = now + TURN_HOLD;
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#3"), at(later), |_| true),
            Turn::Update,
            "held for too long"
        );
    }

    #[test]
    fn a_free_turn_goes_to_the_higher_priority_not_the_first_asker() {
        // Regression: the turn went to whoever asked first after the holder released it, so a
        // `priority:p0` pull request waited behind every `priority:p3` one of its repository.
        let mut turns = MergeTurns::default();
        let now = Instant::now();
        let alive = |_: &str| true;
        let low = Rank {
            priority: 3,
            ..plain("a/o/r#2")
        };
        let urgent = Rank {
            priority: 0,
            since: 50,
            ..plain("a/o/r#3")
        };
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#1"), at(now), alive),
            Turn::Update
        );
        assert!(matches!(
            turns.ask(REPO, &low, at(now), alive),
            Turn::Wait { .. }
        ));
        assert!(matches!(
            turns.ask(REPO, &urgent, at(now), alive),
            Turn::Wait { .. }
        ));
        turns.release("a/o/r#1");
        assert_eq!(
            turns.ask(REPO, &low, at(now), alive),
            Turn::Wait {
                holder: "a/o/r#3".into(),
                first: true
            },
            "the p3 pull request asks first and still waits for the p0 one"
        );
        assert_eq!(turns.ask(REPO, &urgent, at(now), alive), Turn::Update);
        turns.release("a/o/r#3");
        assert_eq!(
            turns.ask(REPO, &low, at(now), alive),
            Turn::Update,
            "then the next one"
        );
    }

    #[test]
    fn the_repository_weight_and_the_wait_break_a_tie() {
        let mut turns = MergeTurns::default();
        let now = Instant::now();
        let alive = |_: &str| true;
        let older = Rank {
            since: 10,
            ..plain("a/o/r#2")
        };
        let newer = Rank {
            since: 20,
            ..plain("a/o/r#3")
        };
        turns.ask(REPO, &plain("a/o/r#1"), at(now), alive);
        turns.ask(REPO, &newer, at(now), alive);
        turns.ask(REPO, &older, at(now), alive);
        turns.release("a/o/r#1");
        assert!(matches!(
            turns.ask(REPO, &newer, at(now), alive),
            Turn::Wait { holder, .. } if holder == "a/o/r#2"
        ));
        let heavy = Rank {
            weight: RepoWeight::High,
            since: 30,
            ..plain("a/o/r#4")
        };
        turns.ask(REPO, &heavy, at(now), alive);
        assert!(matches!(
            turns.ask(REPO, &older, at(now), alive),
            Turn::Wait { holder, .. } if holder == "a/o/r#4"
        ));
    }

    #[test]
    fn an_overlong_holder_hands_the_turn_on_even_with_the_highest_priority() {
        let mut turns = MergeTurns::default();
        let now = Instant::now();
        let alive = |_: &str| true;
        let urgent = Rank {
            priority: 0,
            ..plain("a/o/r#1")
        };
        let low = Rank {
            priority: 3,
            ..plain("a/o/r#2")
        };
        assert_eq!(turns.ask(REPO, &urgent, at(now), alive), Turn::Update);
        assert!(matches!(
            turns.ask(REPO, &low, at(now), alive),
            Turn::Wait { .. }
        ));
        let later = now + TURN_HOLD;
        assert!(
            matches!(
                turns.ask(REPO, &low, at(later - Duration::from_secs(1)), alive),
                Turn::Wait { .. }
            ),
            "it keeps asking while the holder is within its hold"
        );
        assert!(
            matches!(
                turns.ask(REPO, &urgent, at(later), alive),
                Turn::Wait { holder, .. } if holder == "a/o/r#2"
            ),
            "the holder past its hold hands the turn on"
        );
        assert!(
            matches!(
                turns.ask(REPO, &urgent, at(later), alive),
                Turn::Wait { holder, .. } if holder == "a/o/r#2"
            ),
            "and comes after the others until one took it"
        );
        assert_eq!(turns.ask(REPO, &low, at(later), alive), Turn::Update);
        turns.release("a/o/r#2");
        assert_eq!(turns.ask(REPO, &urgent, at(later), alive), Turn::Update);
    }

    #[test]
    fn a_waiter_that_stops_asking_drops_out() {
        let mut turns = MergeTurns::default();
        let now = Instant::now();
        let alive = |_: &str| true;
        let urgent = Rank {
            priority: 0,
            ..plain("a/o/r#2")
        };
        turns.ask(REPO, &plain("a/o/r#1"), at(now), alive);
        turns.ask(REPO, &urgent, at(now), alive);
        turns.release("a/o/r#1");
        let later = now + WAITER_STALE;
        assert_eq!(
            turns.ask(REPO, &plain("a/o/r#3"), at(later), alive),
            Turn::Update
        );
    }
}
