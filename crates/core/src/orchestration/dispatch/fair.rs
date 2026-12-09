//! Fair share of the worker slots across repositories (#959). Every repository with Autopilot
//! on that has ready work or running workers gets a share of `max_workers` by its weight
//! (`repos[].weight`, #2363: high 2, normal 1, low 0.5; one weight for all is the equal share);
//! starts rotate across repositories (the repository that started most recently goes to the
//! end), an urgent issue (`priority:p0`) moves its repository to the front, a next release due
//! soon moves its repository ahead of the rotation (#1850), and slots no other repository can use
//! flow to those with more ready work, so no slot idles while anything is ready. A release that
//! cannot make its date at its share lets its repository take more, bounded so every other
//! active repository keeps a slot. Pure: the dispatcher passes counts and the rotation in and runs the
//! starts it gets back. `docs/orchestrator/queue-order.md` walks through it with examples.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::host_wait::WaitRelease;
use crate::orchestration::config::RepoWeight;
use crate::orchestration::read_model::{ReadModel, RepoModel};
use crate::orchestration::release::{self, State};

/// One repository with Autopilot on as the planner sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Demand {
    /// `<account>/<owner/repo>`.
    pub key: String,
    /// Workers of this repository running now (here and on satellites).
    pub running: u32,
    /// Ready issues that may start.
    pub ready: u32,
    /// Of those, the urgent ones (`priority:p0`).
    pub urgent: u32,
    /// Score of the best ready issue; orders repositories that never started yet.
    pub best_score: i64,
    /// The repository's next release when it is due soon and has ready work (#1850).
    pub deadline: Option<Deadline>,
    /// Its weight for the share and the order (`repos[].weight`, #2363).
    pub weight: RepoWeight,
}

impl Demand {
    /// One of its issues started: the counts the planner reads move on. The next release's
    /// issues start first inside a repository (release management rule 12), so a start uses up
    /// ready release work first.
    pub fn started(&mut self) {
        self.running += 1;
        self.ready = self.ready.saturating_sub(1);
        self.urgent = self.urgent.saturating_sub(1);
        if let Some(deadline) = &mut self.deadline {
            deadline.ready = deadline.ready.saturating_sub(1);
        }
    }

    /// Nothing of it starts this tick (no host takes its issues): it sits out the rest.
    pub fn skip(&mut self) {
        self.ready = 0;
        if let Some(deadline) = &mut self.deadline {
            deadline.ready = 0;
        }
    }

    /// Its due release with ready work left, if any.
    fn due(&self) -> Option<&Deadline> {
        self.deadline.as_ref().filter(|d| d.ready > 0)
    }
}

/// The next release of a repository, due within the window of its score weights
/// (`score.release_due_days`), as the planner weighs it (#1850).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deadline {
    /// Whole days until it is due: 0 today, negative overdue.
    pub days: i64,
    /// Its issues not done yet: open or being worked on.
    pub open: u32,
    /// Of them, those ready to start now.
    pub ready: u32,
}

impl Deadline {
    /// The release due in `days` with `open` issues not done, `ready` of them ready, when it
    /// weighs in: due within `window` days (or overdue) and ready work to start.
    #[must_use]
    pub fn soon(days: i64, open: u32, ready: u32, window: i64) -> Option<Self> {
        (days <= window && ready > 0).then_some(Self { days, open, ready })
    }

    /// The days left to work on it: today counts, so due today leaves one; `None` overdue.
    fn days_left(&self) -> Option<u64> {
        u64::try_from(self.days).ok().map(|d| d + 1)
    }

    /// Slots it needs to make its date when every slot finishes [`ISSUES_PER_SLOT_DAY`] issue a
    /// day: its open issues over the days left, rounded up; overdue all of them at once.
    #[must_use]
    pub fn need(&self) -> u32 {
        self.days_left().map_or(self.open, |days| {
            let per_slot = days.saturating_mul(ISSUES_PER_SLOT_DAY);
            u32::try_from(u64::from(self.open).div_ceil(per_slot)).unwrap_or(u32::MAX)
        })
    }

    /// Deadline pressure: open issues per day left, in thousandths; overdue the highest.
    #[must_use]
    pub fn pressure(&self) -> u64 {
        self.days_left()
            .map_or(u64::MAX, |days| u64::from(self.open) * 1000 / days)
    }
}

/// The next release of `repo` as the planner weighs it (#1850): due within `window` days of
/// `today` (or overdue) with ready work; its issues not done are the release's open and running
/// items in this repository, its ready ones the startable issues of the next release.
#[must_use]
pub fn deadline_of(repo: &RepoModel, window: i64, today: time::Date) -> Option<Deadline> {
    let next = repo.release.releases.iter().find(|r| r.next)?;
    let days = release::due_in_days(next.due.as_deref()?, today)?;
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let open = repo
        .release
        .items
        .iter()
        .filter(|i| i.repo.is_none() && matches!(i.state, State::Open | State::InProgress))
        .count();
    let ready = repo
        .issues
        .iter()
        .filter(|i| i.next_release && i.startable())
        .count();
    Deadline::soon(days, count(open), count(ready), window)
}

/// The release a held repository waits for (#1850): the most pressing of `plan.pressed`, unless
/// `key` is that repository itself (it waits for the others' first slots, the plain share).
#[must_use]
pub fn wait_release(plan: &Plan, key: &str, model: &ReadModel) -> Option<WaitRelease> {
    let first = plan.pressed.first().filter(|k| *k != key)?;
    let repo = model
        .repos
        .iter()
        .find(|r| format!("{}/{}", r.account_id, r.full_name) == *first)?;
    let next = repo.release.releases.iter().find(|r| r.next)?;
    Some(WaitRelease {
        repo: repo.full_name.clone(),
        title: next.title.clone(),
        due: next.due.clone()?,
    })
}

/// The repository of a higher weight a held repository waits for (#2363), as `owner/repo`;
/// `None` when the weight is not why `key` waits.
#[must_use]
pub fn wait_favored(plan: &Plan, key: &str, model: &ReadModel) -> Option<String> {
    let favored = plan.favored.get(key)?;
    model
        .repos
        .iter()
        .find(|r| format!("{}/{}", r.account_id, r.full_name) == *favored)
        .map(|r| r.full_name.clone())
}

/// What a held repository waits for, as its wait entry names it: the release due soon that takes
/// the slots ([`wait_release`], #1850), else the repository of a higher weight
/// ([`wait_favored`], #2363); a release behind its date is the stronger reason.
#[must_use]
pub fn wait_why(
    plan: &Plan,
    key: &str,
    model: &ReadModel,
) -> (Option<WaitRelease>, Option<String>) {
    match wait_release(plan, key, model) {
        Some(release) => (Some(release), None),
        None => (None, wait_favored(plan, key, model)),
    }
}

/// Issues one worker slot is assumed to finish per day for [`Deadline::need`] (#1850). Cautious
/// on purpose: a run, its checks, the review and the merge, with the questions in between, often
/// take most of a day; a faster pace only means a release needs the extra slots less often.
pub const ISSUES_PER_SLOT_DAY: u64 = 1;

/// Which repository started when, kept by the dispatcher across ticks (in memory).
///
/// The rotation is weighted (stride scheduling): every start moves the repository on by its
/// stride, `high` 1, `normal` 2, `low` 4; the lowest pass goes first, of equal passes the one
/// whose last start is the oldest. So where slots are scarce (fewer than the active
/// repositories, every share rounded up to one), a `high` repository still starts twice as often
/// as a `normal` one and four times as often as a `low` one, and none waits for ever. A
/// repository never lags further behind the others with ready work than the largest stride among
/// them, so one that had nothing to do for a while gets no run of starts when it returns. With
/// every repository on one weight it is the plain rotation of #959.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Turns {
    /// Starts so far; orders equal passes by their last start.
    next: u64,
    /// Per repository: its pass and the number of its last start.
    last: BTreeMap<String, (u64, u64)>,
}

/// How far a start moves a repository of `weight` on in the rotation (#2363).
fn stride(weight: RepoWeight) -> u64 {
    u64::from(units(RepoWeight::High) / units(weight))
}

impl Turns {
    /// `key` of `weight` just started a worker while `ready` (key and weight) have ready work:
    /// it moves on by its stride from its pass, or from the lowest pass of the others less the
    /// largest stride among `ready` where it lags further behind (a first start: from that
    /// lowest pass).
    pub fn started(&mut self, key: &str, weight: RepoWeight, ready: &[(&str, RepoWeight)]) {
        self.next += 1;
        let lag = ready
            .iter()
            .map(|&(_, w)| stride(w))
            .fold(stride(weight), u64::max);
        let floor = ready
            .iter()
            .filter(|(k, _)| *k != key)
            .filter_map(|(k, _)| self.last.get(*k).map(|&(pass, _)| pass))
            .min();
        let base = match (self.last.get(key).map(|&(pass, _)| pass), floor) {
            (Some(own), Some(floor)) => own.max(floor.saturating_sub(lag)),
            (Some(own), None) => own,
            (None, floor) => floor.unwrap_or(0),
        };
        self.last
            .insert(key.to_owned(), (base + stride(weight), self.next));
    }

    /// Forgets repositories that no longer take part (Autopilot off, removed).
    pub fn retain(&mut self, keys: &[&str]) {
        self.last.retain(|key, _| keys.contains(&key.as_str()));
    }

    /// Position in the rotation: never started first, then the lowest pass, then the longest
    /// ago.
    fn position(&self, key: &str) -> Option<(u64, u64)> {
        self.last.get(key).copied()
    }
}

/// The equal share of `max_workers` for `active` repositories: rounded down, at least one.
#[must_use]
pub fn share(max_workers: u32, active: usize) -> u32 {
    let active = u32::try_from(active.max(1)).unwrap_or(u32::MAX);
    (max_workers / active).max(1)
}

/// A weight in whole units (#2363): high 2, normal 1 and low 0.5, doubled so all are integers.
#[must_use]
pub const fn units(weight: RepoWeight) -> u32 {
    match weight {
        RepoWeight::High => 4,
        RepoWeight::Normal => 2,
        RepoWeight::Low => 1,
    }
}

/// The share of `max_workers` for a repository of `weight` when the active repositories' weights
/// add up to `total` units (#2363): `max_workers × weight ÷ total`, rounded down, at least one.
/// With every weight equal it is [`share`].
#[must_use]
pub fn weighted_share(max_workers: u32, weight: RepoWeight, total: u32) -> u32 {
    let part = u64::from(max_workers) * u64::from(units(weight)) / u64::from(total.max(1));
    u32::try_from(part).unwrap_or(u32::MAX).max(1)
}

/// Running workers over the weight, as an integer that orders like it (#2363): high counts each
/// worker once, normal twice, low four times.
fn load(running: u32, weight: RepoWeight) -> u64 {
    u64::from(running) * u64::from(units(RepoWeight::High) / units(weight))
}

/// The order key of the weights for a start at `tier` (#2363). Below the share: running per
/// weight, so a repository without a worker always ties for the front and the rotation brings
/// it in. A leftover slot: running per weight after the start, so it goes to the higher weight
/// where the counts are in proportion (high 4 + 1 before normal 2 + 1 before low 1 + 1).
fn weight_key(tier: u8, running: u32, weight: RepoWeight) -> u64 {
    if tier == LEFTOVER {
        load(running.saturating_add(1), weight)
    } else {
        load(running, weight)
    }
}

/// The planner's last tier: slots beyond every share.
const LEFTOVER: u8 = 3;

/// What to start this tick and which repositories the share holds back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Repository keys in start order; a key may repeat.
    pub starts: Vec<String>,
    /// Repositories with ready work left that wait because they are at their share while
    /// another repository below its share still has ready work, or (#1850) because a release
    /// due soon takes the slots beyond their first.
    pub held: Vec<String>,
    /// Repositories whose next release cannot make its date at their share and so may take
    /// more (#1850), most pressing first; they are why `held` wait while this is not empty.
    pub pressed: Vec<String>,
    /// Of `held`: those that wait because a repository of a higher weight takes the slot
    /// (#2363), each with that repository's key. Only where the weight is the cause: the held
    /// repository's own share is below the equal one, or the favored one is below its share only
    /// because of its weight. Never names a repository of low weight.
    pub favored: BTreeMap<String, String>,
}

/// Plans up to `free` starts over `repos` with `max_workers` as the global limit.
///
/// Every active repository's share is [`weighted_share`] by its weight (#2363). Without a release
/// behind its date, repositories below their share come first; among them (and among the rest,
/// which take the leftover slots) an urgent issue goes first, then a release due soon (highest
/// pressure, then earliest date), then, only while the weights differ, the fewest running workers
/// per weight (for a leftover slot: after the start, [`weight_key`]), then the rotation (a repository that never started first, among those the higher
/// weight), then the best score, then the key. With one (#1850), every repository with ready work
/// first gets its first slot, then the pressed repositories fill up to what they need, at most
/// leaving one slot for each other active repository, then the rest fill up to their share, then
/// the leftover. With every repository of the same weight this is the plan of #959 and #1850.
#[must_use]
pub fn plan(repos: &[Demand], turns: &Turns, free: u32, max_workers: u32) -> Plan {
    let is_active = |r: &Demand| r.ready > 0 || r.running > 0;
    let active = repos.iter().filter(|r| is_active(r)).count();
    if active == 0 {
        return Plan::default();
    }
    let equal = share(max_workers, active);
    let total: u32 = repos
        .iter()
        .filter(|r| is_active(r))
        .map(|r| units(r.weight))
        .sum();
    // Only differing weights change the order; with one weight it stays exactly as before.
    let mut weights = repos.iter().filter(|r| is_active(r)).map(|r| r.weight);
    let first = weights.next();
    let mixed = weights.any(|w| Some(w) != first);
    let shares: Vec<u32> = repos
        .iter()
        .map(|r| weighted_share(max_workers, r.weight, total))
        .collect();
    // Most a pressed repository may hold: one slot stays for every other active repository.
    let others = u32::try_from(active - 1).unwrap_or(u32::MAX);
    let room = max_workers.saturating_sub(others);
    let mut repos: Vec<Demand> = repos.to_vec();
    let limit: Vec<u32> = repos
        .iter()
        .zip(&shares)
        .map(|(r, &share)| r.due().map_or(share, |d| d.need().min(room).max(share)))
        .collect();
    let pressed: Vec<bool> = limit.iter().zip(&shares).map(|(l, s)| l > s).collect();
    let any_pressed = pressed.iter().any(|p| *p);
    let mut turns = turns.clone();
    let mut starts = Vec::new();
    for _ in 0..free {
        let tier = |i: usize, r: &Demand| -> u8 {
            if !any_pressed {
                if r.running < shares[i] { 0 } else { LEFTOVER }
            } else if r.running == 0 {
                0
            } else if pressed[i] && r.due().is_some() && r.running < limit[i] {
                1
            } else if r.running < shares[i] {
                2
            } else {
                LEFTOVER
            }
        };
        let Some(i) = (0..repos.len())
            .filter(|&i| repos[i].ready > 0)
            .min_by_key(|&i| {
                let r = &repos[i];
                let tier = tier(i, r);
                (
                    tier,
                    r.urgent.min(r.ready) == 0,
                    r.due().map_or((true, Reverse(0), 0), |d| {
                        (false, Reverse(d.pressure()), d.days)
                    }),
                    if mixed {
                        weight_key(tier, r.running, r.weight)
                    } else {
                        0
                    },
                    turns.position(&r.key),
                    Reverse(units(r.weight)),
                    Reverse(r.best_score),
                    &r.key,
                )
            })
        else {
            break;
        };
        repos[i].started();
        let ready: Vec<(&str, RepoWeight)> = repos
            .iter()
            .filter(|r| r.ready > 0)
            .map(|r| (r.key.as_str(), r.weight))
            .collect();
        turns.started(&repos[i].key, repos[i].weight, &ready);
        starts.push(repos[i].key.clone());
    }
    // The limit a repository is held to now: what it needs while its release has ready work.
    let own = |i: usize| {
        if pressed[i] && repos[i].due().is_some() {
            limit[i]
        } else {
            shares[i]
        }
    };
    let wants = |i: usize| repos[i].ready > 0 && repos[i].running < own(i);
    let starved = (0..repos.len()).any(wants);
    let extra = (0..repos.len()).any(|i| pressed[i] && repos[i].running > shares[i]);
    let held: Vec<usize> = (0..repos.len())
        .filter(|&i| {
            let r = &repos[i];
            r.ready > 0
                && ((r.running >= own(i) && starved)
                    || (extra && !pressed[i] && r.running >= 1 && r.running < shares[i]))
        })
        .collect();
    // The repository of a higher weight a held one waits for, where the weight is the cause: the
    // held one is at a share below the equal one, or the other wants a slot it would not want at
    // the equal share. The highest weight first, then the fewest workers per weight.
    let favored = held
        .iter()
        .filter_map(|&i| {
            let r = &repos[i];
            (0..repos.len())
                .filter(|&j| {
                    let o = &repos[j];
                    wants(j)
                        && units(o.weight) > units(r.weight)
                        && (r.running < equal || o.running >= equal)
                })
                .min_by_key(|&j| {
                    let o = &repos[j];
                    (Reverse(units(o.weight)), load(o.running, o.weight), &o.key)
                })
                .map(|j| (r.key.clone(), repos[j].key.clone()))
        })
        .collect();
    let held = held.into_iter().map(|i| repos[i].key.clone()).collect();
    let mut order: Vec<usize> = (0..repos.len()).filter(|&i| pressed[i]).collect();
    order.sort_by_key(|&i| {
        let d = repos[i].deadline.as_ref();
        (
            Reverse(d.map_or(0, Deadline::pressure)),
            d.map_or(i64::MAX, |d| d.days),
            repos[i].key.clone(),
        )
    });
    let pressed = order.into_iter().map(|i| repos[i].key.clone()).collect();
    Plan {
        starts,
        held,
        pressed,
        favored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: u32 = 8;

    fn repo(key: &str, running: u32, ready: u32) -> Demand {
        Demand {
            key: key.to_owned(),
            running,
            ready,
            urgent: 0,
            best_score: 0,
            deadline: None,
            weight: RepoWeight::Normal,
        }
    }

    fn keys(n: usize, ready: u32) -> Vec<Demand> {
        (0..n).map(|i| repo(&format!("a/r{i}"), 0, ready)).collect()
    }

    fn per_repo(repos: &[Demand], starts: &[String]) -> Vec<u32> {
        repos
            .iter()
            .map(|r| {
                u32::try_from(starts.iter().filter(|s| **s == r.key).count()).unwrap_or(u32::MAX)
            })
            .collect()
    }

    /// Runs `plan` and applies its starts, as the dispatcher does.
    fn tick(repos: &mut [Demand], turns: &mut Turns, max: u32) -> Plan {
        let running: u32 = repos.iter().map(|r| r.running).sum();
        let plan = plan(repos, turns, max.saturating_sub(running), max);
        for key in &plan.starts {
            let ready: Vec<(String, RepoWeight)> = repos
                .iter()
                .filter(|r| r.ready > 0)
                .map(|r| (r.key.clone(), r.weight))
                .collect();
            let ready: Vec<(&str, RepoWeight)> =
                ready.iter().map(|(k, w)| (k.as_str(), *w)).collect();
            let repo = repos.iter_mut().find(|r| r.key == *key).unwrap();
            repo.started();
            turns.started(key, repo.weight, &ready);
        }
        plan
    }

    #[test]
    fn the_share_is_an_equal_part_rounded_down_and_at_least_one() {
        assert_eq!(share(8, 1), 8);
        assert_eq!(share(8, 2), 4);
        assert_eq!(share(8, 3), 2);
        assert_eq!(share(8, 8), 1);
        assert_eq!(share(8, 12), 1);
        assert_eq!(share(8, 0), 8);
    }

    #[test]
    fn two_three_and_eight_repositories_split_eight_slots_fairly() {
        for (n, want) in [(2, vec![4, 4]), (3, vec![3, 3, 2]), (8, vec![1; 8])] {
            let repos = keys(n, 10);
            let plan = plan(&repos, &Turns::default(), MAX, MAX);
            assert_eq!(per_repo(&repos, &plan.starts), want, "{n} repositories");
            assert!(plan.held.is_empty(), "{n} repositories: nobody is starved");
        }
    }

    #[test]
    fn a_single_repository_gets_every_slot() {
        let repos = keys(1, 20);
        let plan = plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(per_repo(&repos, &plan.starts), [8]);
    }

    #[test]
    fn slots_no_other_repository_can_use_flow_to_the_one_with_more_work() {
        let repos = vec![
            repo("a/big", 0, 10),
            repo("a/small", 0, 1),
            repo("a/idle", 2, 0),
        ];
        // Three active repositories: share 2; small takes one, idle none, big the rest.
        let plan = plan(&repos, &Turns::default(), 6, MAX);
        assert_eq!(per_repo(&repos, &plan.starts), [5, 1, 0]);
        assert!(plan.held.is_empty());
    }

    #[test]
    fn a_repository_at_its_share_waits_while_another_below_it_has_work() {
        // `big` filled every slot before `new` had work; the next free slot goes to `new`.
        let mut repos = vec![repo("a/big", 8, 5), repo("a/new", 0, 3)];
        let none = plan(&repos, &Turns::default(), 0, MAX);
        assert!(none.starts.is_empty());
        assert_eq!(none.held, ["a/big"]);
        repos[0].running = 7;
        let one = plan(&repos, &Turns::default(), 1, MAX);
        assert_eq!(one.starts, ["a/new"]);
        assert_eq!(one.held, ["a/big"]);
    }

    #[test]
    fn starts_rotate_across_ticks() {
        let mut repos = keys(3, 10);
        let mut turns = Turns::default();
        let mut order = Vec::new();
        for _ in 0..6 {
            // One slot frees per tick: the repository that started longest ago goes next.
            let plan = tick(&mut repos, &mut turns, 1);
            order.extend(plan.starts);
            for r in &mut repos {
                r.running = 0;
            }
        }
        assert_eq!(order, ["a/r0", "a/r1", "a/r2", "a/r0", "a/r1", "a/r2"]);
    }

    /// Round robin under load (#1511): one repository with far more and better scored work than
    /// the others, one slot freeing per tick. Every repository with ready work starts within one
    /// round of the others, none gets two starts ahead, and a repository without ready work (it
    /// waits for answers) holds no slot and delays nobody.
    #[test]
    fn round_robin_keeps_every_repository_with_work_within_one_start_of_the_others() {
        let mut repos = vec![
            repo("a/big", 0, 1_000),
            repo("a/marketcrow", 0, 40),
            repo("a/small", 0, 40),
            repo("a/waiting", 0, 0),
        ];
        repos[0].best_score = 1_000;
        let mut turns = Turns::default();
        // Fill the slots, then let the oldest worker finish each tick.
        let mut running: std::collections::VecDeque<String> =
            tick(&mut repos, &mut turns, 3).starts.into();
        let mut since: BTreeMap<String, u32> = BTreeMap::new();
        for round in 0..90 {
            let done = running.pop_front().unwrap();
            repos.iter_mut().find(|r| r.key == done).unwrap().running -= 1;
            let plan = tick(&mut repos, &mut turns, 3);
            assert_eq!(plan.starts.len(), 1, "round {round}: no slot idles");
            running.extend(plan.starts.iter().cloned());
            for r in repos.iter().filter(|r| r.ready > 0) {
                let gap = since.entry(r.key.clone()).or_default();
                *gap = if plan.starts.contains(&r.key) {
                    0
                } else {
                    *gap + 1
                };
                assert!(*gap < 3, "round {round}: {} waited {gap} starts", r.key);
            }
            let counts: Vec<u32> = repos
                .iter()
                .filter(|r| r.key != "a/waiting")
                .map(|r| r.running)
                .collect();
            assert!(
                counts.iter().max().unwrap() - counts.iter().min().unwrap() <= 1,
                "round {round}: {counts:?}"
            );
        }
        // 3 at the start plus 90: each of the three took 31.
        assert_eq!(repos[0].ready, 1_000 - 31);
        assert_eq!(repos[1].ready, 40 - 31);
        assert_eq!(repos[2].ready, 40 - 31);
        assert_eq!(repos[3].running, 0);
    }

    #[test]
    fn repositories_that_never_started_go_by_their_best_score() {
        let mut repos = keys(2, 3);
        repos[1].best_score = 50;
        let plan = plan(&repos, &Turns::default(), 1, MAX);
        assert_eq!(plan.starts, ["a/r1"]);
    }

    #[test]
    fn an_urgent_issue_moves_its_repository_to_the_front() {
        let mut repos = keys(3, 4);
        let mut turns = Turns::default();
        tick(&mut repos, &mut turns, 3);
        for r in &mut repos {
            r.running = 0;
        }
        // r2 started last, so it would go last; its urgent issue puts it first.
        repos[2].urgent = 1;
        let plan = tick(&mut repos, &mut turns, 1);
        assert_eq!(plan.starts, ["a/r2"]);
        // Once the urgent issue runs, the rotation holds again.
        for r in &mut repos {
            r.running = 0;
        }
        let plan = tick(&mut repos, &mut turns, 1);
        assert_eq!(plan.starts, ["a/r0"]);
    }

    #[test]
    fn an_urgent_issue_respects_the_global_limit() {
        let mut repos = vec![repo("a/busy", 4, 3), repo("a/hot", 4, 2)];
        repos[1].urgent = 2;
        let plan = plan(&repos, &Turns::default(), 0, MAX);
        assert!(plan.starts.is_empty());
    }

    #[test]
    fn a_repository_leaving_mid_run_frees_its_share() {
        let mut repos = keys(4, 10);
        let mut turns = Turns::default();
        tick(&mut repos, &mut turns, MAX);
        assert_eq!(repos.iter().map(|r| r.running).collect::<Vec<_>>(), [2; 4]);
        // r3 is switched off: its workers stop and it is gone from the list.
        repos.pop();
        turns.retain(&repos.iter().map(|r| r.key.as_str()).collect::<Vec<_>>());
        let plan = tick(&mut repos, &mut turns, MAX);
        assert_eq!(plan.starts.len(), 2);
        assert_eq!(
            repos.iter().map(|r| r.running).collect::<Vec<_>>(),
            [3, 3, 2],
            "share 2 each, the two free slots rotate on"
        );
    }

    #[test]
    fn the_global_limit_is_never_exceeded() {
        for n in 1..=10 {
            for ready in [0, 1, 3, 20] {
                let mut repos = keys(n, ready);
                let mut turns = Turns::default();
                for round in 0..5 {
                    tick(&mut repos, &mut turns, MAX);
                    let running: u32 = repos.iter().map(|r| r.running).sum();
                    assert!(running <= MAX, "{n} repos, {ready} ready, round {round}");
                    // Work-conserving: a slot stays free only when nothing is ready.
                    assert!(
                        running == MAX || repos.iter().all(|r| r.ready == 0),
                        "{n} repos, {ready} ready, round {round}: a slot idles"
                    );
                    if let Some(r) = repos.iter_mut().find(|r| r.running > 0) {
                        r.running -= 1;
                    }
                }
            }
        }
    }

    fn due(key: &str, ready: u32, days: i64, open: u32) -> Demand {
        Demand {
            deadline: Some(Deadline { days, open, ready }),
            ..repo(key, 0, ready)
        }
    }

    #[test]
    fn a_deadline_weighs_in_only_soon_and_with_ready_work() {
        assert_eq!(
            Deadline::soon(6, 3, 1, 14),
            Some(Deadline {
                days: 6,
                open: 3,
                ready: 1
            })
        );
        assert_eq!(Deadline::soon(-2, 3, 1, 14).map(|d| d.days), Some(-2));
        assert_eq!(Deadline::soon(15, 3, 1, 14), None, "beyond the window");
        assert_eq!(Deadline::soon(1, 3, 0, 14), None, "nothing ready");
    }

    /// Need and pressure by due distance (#1850): one issue per slot and day, today counts.
    #[test]
    fn need_and_pressure_by_due_distance() {
        for (name, days, open, need, pressure) in [
            ("30 days, 6 open", 30, 6, 1, 193),
            ("7 days, 16 open", 7, 16, 2, 2000),
            ("1 day, 6 open", 1, 6, 3, 3000),
            ("today, 4 open", 0, 4, 4, 4000),
            ("overdue, 4 open", -1, 4, 4, u64::MAX),
            ("overdue, nothing open", -5, 0, 0, u64::MAX),
        ] {
            let d = Deadline {
                days,
                open,
                ready: 1,
            };
            assert_eq!(d.need(), need, "{name}: need");
            assert_eq!(d.pressure(), pressure, "{name}: pressure");
        }
    }

    /// Order (#1850): p0 first, then releases due soon by pressure and date, then the rotation;
    /// none of them is behind, so the shares stay equal.
    #[test]
    fn urgent_then_due_releases_then_the_rotation() {
        let mut repos = vec![
            repo("a/plain", 0, 5),
            due("a/later", 5, 6, 3),
            due("a/soon", 5, 1, 2),
            repo("a/urgent", 0, 5),
            due("a/same-pressure-later", 5, 3, 4),
        ];
        repos[0].best_score = 9_000;
        repos[3].urgent = 1;
        let plan = plan(&repos, &Turns::default(), 5, 10);
        // soon: 2 open / 2 days = 1000; same-pressure-later: 4 / 4 = 1000, due later; later:
        // 3 / 7 = 428. Each fills its share of 2 before the next; the rotation comes after.
        assert_eq!(
            plan.starts,
            [
                "a/urgent",
                "a/soon",
                "a/soon",
                "a/same-pressure-later",
                "a/same-pressure-later"
            ]
        );
        let plan = super::plan(&repos, &Turns::default(), 8, 10);
        assert_eq!(&plan.starts[5..], ["a/later", "a/later", "a/plain"]);
        assert!(plan.pressed.is_empty());
        assert_eq!(
            plan.held,
            ["a/later", "a/soon", "a/same-pressure-later"],
            "at their share while urgent and plain are below theirs"
        );
        // Every slot: the equal share each.
        let plan = super::plan(&repos, &Turns::default(), 10, 10);
        assert_eq!(per_repo(&repos, &plan.starts), [2, 2, 2, 2, 2]);
    }

    /// A release behind its date (#1850) takes more than the equal share, at most what leaves
    /// one slot for each other active repository; those wait and say why.
    #[test]
    fn a_release_behind_its_date_exceeds_the_share_but_starves_nobody() {
        let mut repos = keys(3, 10);
        repos.insert(0, due("a/hot", 10, -1, 20));
        let plan = plan(&repos, &Turns::default(), MAX, MAX);
        // Share 2; room 8 - 3 = 5; overdue needs all 20.
        assert_eq!(per_repo(&repos, &plan.starts), [5, 1, 1, 1]);
        assert_eq!(plan.starts[0], "a/hot");
        assert_eq!(plan.pressed, ["a/hot"]);
        // The others wait for the release; it waits at its room for theirs.
        assert_eq!(plan.held, ["a/hot", "a/r0", "a/r1", "a/r2"]);
        // Only as much as it needs: 6 open over 3 days need 2 slots, the share already.
        repos[0].deadline = Some(Deadline {
            days: 2,
            open: 6,
            ready: 6,
        });
        let plan = super::plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(per_repo(&repos, &plan.starts), [2, 2, 2, 2]);
        assert!(plan.pressed.is_empty());
        // 12 open over 3 days need 4: two beyond the share.
        repos[0].deadline = Some(Deadline {
            days: 2,
            open: 12,
            ready: 6,
        });
        let plan = super::plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(per_repo(&repos, &plan.starts), [4, 2, 1, 1]);
        // The extra slots go to release work only: with one ready release issue, one start.
        repos[0].deadline = Some(Deadline {
            days: -1,
            open: 20,
            ready: 1,
        });
        let plan = super::plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(per_repo(&repos, &plan.starts), [2, 2, 2, 2]);
    }

    /// Under load, one slot freeing per tick: an overdue release holds at most its room and every
    /// other repository with ready work keeps a worker (#1850).
    #[test]
    fn a_pressed_release_never_takes_the_last_slot_of_another_repository() {
        let mut repos = keys(3, 200);
        repos.insert(0, due("a/hot", 200, -3, 300));
        let mut turns = Turns::default();
        let mut running: std::collections::VecDeque<String> =
            tick(&mut repos, &mut turns, MAX).starts.into();
        for round in 0..120 {
            let done = running.pop_front().unwrap();
            repos.iter_mut().find(|r| r.key == done).unwrap().running -= 1;
            let plan = tick(&mut repos, &mut turns, MAX);
            assert_eq!(plan.starts.len(), 1, "round {round}: no slot idles");
            running.extend(plan.starts.iter().cloned());
            assert!(repos[0].running <= 5, "round {round}: {}", repos[0].running);
            for r in &repos[1..] {
                assert!(r.running >= 1, "round {round}: {} starved", r.key);
            }
        }
        assert_eq!(repos[0].running, 5);
    }

    /// Two releases behind: the more pressing one fills up first, both within their room.
    #[test]
    fn two_pressed_releases_go_by_pressure() {
        let repos = vec![
            due("a/late", 10, 3, 40),
            due("a/overdue", 10, -1, 6),
            repo("a/plain", 0, 10),
        ];
        let plan = plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(plan.pressed, ["a/overdue", "a/late"]);
        // Share 2, room 6: first slots for all three, then overdue (needs 6) to 6, then late.
        assert_eq!(per_repo(&repos, &plan.starts), [1, 6, 1]);
        assert_eq!(plan.held, ["a/overdue", "a/plain"]);
    }

    /// Without due dates nothing changes (#1850): a deadline outside the window is `None` and
    /// every earlier test runs with `deadline: None`. A due release that is not behind changes
    /// the order and takes leftover slots first, never another repository's share.
    #[test]
    fn a_release_not_behind_keeps_the_equal_share() {
        let mut repos = keys(5, 10);
        repos[4].deadline = Deadline::soon(10, 3, 3, 14);
        let leftover = plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(
            per_repo(&repos, &leftover.starts),
            [2, 1, 1, 1, 3],
            "leftover first, then the rotation"
        );
        for n in [2, 4, 8] {
            let plain = keys(n, 10);
            let mut dated = plain.clone();
            dated[n - 1].deadline = Deadline::soon(10, 3, 3, 14);
            let a = plan(&plain, &Turns::default(), MAX, MAX);
            let b = plan(&dated, &Turns::default(), MAX, MAX);
            let sorted = |mut v: Vec<u32>| {
                v.sort_unstable();
                v
            };
            assert_eq!(
                sorted(per_repo(&plain, &a.starts)),
                sorted(per_repo(&dated, &b.starts)),
                "{n}"
            );
            assert_eq!(b.starts[0], format!("a/r{}", n - 1), "{n}: it goes first");
            assert!(b.pressed.is_empty());
        }
    }

    /// The slot example of `docs/orchestrator/queue-order.md` ("Worked example: ten slots, eight
    /// repositories"); keep both in step.
    #[test]
    fn docs_queue_order_slot_example() {
        let mut repos: Vec<Demand> = ["app", "api", "cli", "docs", "lib", "ops", "site", "web"]
            .iter()
            .map(|name| repo(&format!("a/{name}"), 0, 3))
            .collect();
        // app: v2.0 due tomorrow, 6 issues open, all ready.
        repos[0] = due("a/app", 6, 1, 6);
        // api: v0.9 due in 6 days, 4 open, all ready.
        repos[1] = due("a/api", 4, 6, 4);
        // cli: a ready priority:p0 issue.
        repos[2].urgent = 1;
        assert_eq!(share(10, 8), 1);
        assert_eq!(repos[0].deadline.as_ref().unwrap().need(), 3);
        assert_eq!(repos[0].deadline.as_ref().unwrap().pressure(), 3000);
        assert_eq!(repos[1].deadline.as_ref().unwrap().need(), 1);
        assert_eq!(repos[1].deadline.as_ref().unwrap().pressure(), 571);
        let mut turns = Turns::default();
        let first = tick(&mut repos, &mut turns, 10);
        assert_eq!(
            first.starts,
            [
                "a/cli", "a/app", "a/api", "a/docs", "a/lib", "a/ops", "a/site", "a/web", "a/app",
                "a/app"
            ]
        );
        assert_eq!(first.pressed, ["a/app"]);
        assert!(first.held.is_empty());
        // Without the due dates: one each, the two leftover slots by the rotation.
        let mut plain: Vec<Demand> = repos
            .iter()
            .map(|r| Demand {
                running: 0,
                ready: 3,
                deadline: None,
                urgent: u32::from(r.key == "a/cli"),
                ..r.clone()
            })
            .collect();
        let without = tick(&mut plain, &mut Turns::default(), 10);
        assert_eq!(&without.starts[8..], ["a/cli", "a/api"]);
        // A worker of docs ends: docs has none left, so its first slot comes back to it.
        repos[3].running -= 1;
        assert_eq!(tick(&mut repos, &mut turns, 10).starts, ["a/docs"]);
        // A worker of app ends: app is below what it needs (3), so the slot stays with it.
        repos[0].running -= 1;
        assert_eq!(tick(&mut repos, &mut turns, 10).starts, ["a/app"]);
        // Once app has no ready release issue left it is held to the equal share again: a slot
        // that frees at ops goes back to ops.
        repos[0].deadline.as_mut().unwrap().ready = 0;
        repos[5].running -= 1;
        assert_eq!(tick(&mut repos, &mut turns, 10).starts, ["a/ops"]);
    }

    /// The held example of `docs/orchestrator/queue-order.md` ("A release behind its date").
    #[test]
    fn docs_queue_order_held_example() {
        let mut repos = vec![
            due("a/app", 10, -1, 9),
            repo("a/docs", 0, 10),
            repo("a/lib", 0, 10),
            repo("a/web", 0, 10),
        ];
        let plan = tick(&mut repos, &mut Turns::default(), 8);
        assert_eq!(per_repo(&repos, &plan.starts), [5, 1, 1, 1]);
        assert_eq!(plan.pressed, ["a/app"]);
        assert_eq!(plan.held, ["a/app", "a/docs", "a/lib", "a/web"]);
    }

    /// The deadline and the wait text's release come from the read model (#1850).
    #[test]
    fn deadline_and_wait_release_from_the_read_model() {
        use crate::orchestration::config::RepoState;
        use crate::orchestration::read_model::{IssueModel, Readiness};
        use crate::orchestration::release::{Item, PlannedRelease, Reason};
        let issue = |number: u64, next_release: bool, readiness: Readiness| IssueModel {
            number,
            title: String::new(),
            html_url: String::new(),
            labels: vec![],
            readiness,
            dependencies: vec![],
            cycle: false,
            cycle_parts: Vec::new(),
            score: 0,
            milestone: None,
            boosted: false,
            reason: None,
            author: None,
            lease: None,
            host_wait: None,
            desktop_wait: None,
            overlap_wait: None,
            resource_wait: None,
            stall: None,
            resolver: None,
            passing: false,
            resolved_by: None,
            triage_waiting: None,
            desktop_moved: None,
            emergency_stop: None,
            pull: None,
            ready: None,
            release: None,
            next_release,
            release_title: None,
            created_at: None,
            outside_focus: false,
        };
        let item = |number: u64, state: State, repo: Option<&str>| Item {
            number,
            title: String::new(),
            html_url: String::new(),
            state,
            reason: Reason::Milestone,
            blockers: vec![],
            late_blockers: Default::default(),
            via: None,
            repo: repo.map(str::to_owned),
            labels: vec![],
            queue: None,
        };
        let mut app = RepoModel {
            account_id: "a".into(),
            full_name: "o/app".into(),
            state: RepoState::Active,
            issues: vec![
                issue(1, true, Readiness::Ready),
                issue(2, true, Readiness::Ready),
                issue(3, true, Readiness::InProgress),
                issue(4, false, Readiness::Ready),
            ],
            release: Default::default(),
            findings: vec![],
            poll_error: None,
            poll_problem: None,
            polled_at: None,
        };
        app.release.items = vec![
            item(1, State::Open, None),
            item(2, State::Open, None),
            item(3, State::InProgress, None),
            item(5, State::Merged, None),
            item(9, State::Open, Some("o/other")),
        ];
        app.release.releases = vec![PlannedRelease {
            id: 7,
            title: "v2.0".into(),
            due: Some("2026-11-24".into()),
            next: true,
            items: vec![],
            forecast: None,
        }];
        let today = time::macros::date!(2026 - 11 - 23);
        assert_eq!(
            deadline_of(&app, 14, today),
            Some(Deadline {
                days: 1,
                open: 3,
                ready: 2
            })
        );
        assert_eq!(deadline_of(&app, 0, today), None, "outside the window");
        let model = ReadModel {
            release_only: Vec::new(),
            polled_at: None,
            repos: vec![app.clone()],
        };
        let plan = Plan {
            pressed: vec!["a/o/app".into()],
            ..Plan::default()
        };
        assert_eq!(
            wait_release(&plan, "a/o/web", &model),
            Some(WaitRelease {
                repo: "o/app".into(),
                title: "v2.0".into(),
                due: "2026-11-24".into()
            })
        );
        assert_eq!(wait_release(&plan, "a/o/app", &model), None, "its own");
        assert_eq!(wait_release(&Plan::default(), "a/o/web", &model), None);
        // The repository of a higher weight a held one waits for, as `owner/repo` (#2363).
        let plan = Plan {
            favored: BTreeMap::from([("a/o/web".to_owned(), "a/o/app".to_owned())]),
            ..Plan::default()
        };
        assert_eq!(
            wait_favored(&plan, "a/o/web", &model).as_deref(),
            Some("o/app")
        );
        assert_eq!(wait_favored(&plan, "a/o/app", &model), None);
        assert_eq!(
            wait_why(&plan, "a/o/web", &model),
            (None, Some("o/app".to_owned()))
        );
        let both = Plan {
            pressed: vec!["a/o/app".into()],
            ..plan
        };
        let (release, favored) = wait_why(&both, "a/o/web", &model);
        assert_eq!(release.map(|r| r.title).as_deref(), Some("v2.0"));
        assert_eq!(favored, None, "the release is the stronger reason");
        app.release.releases[0].due = None;
        assert_eq!(deadline_of(&app, 14, today), None, "no due date");
    }

    fn weighted(key: &str, running: u32, ready: u32, weight: RepoWeight) -> Demand {
        Demand {
            weight,
            ..repo(key, running, ready)
        }
    }

    #[test]
    fn the_weighted_share_is_rounded_down_and_at_least_one() {
        use RepoWeight::{High, Low, Normal};
        // High, normal, low: 4 + 2 + 1 = 7 units of 8 slots.
        assert_eq!(weighted_share(8, High, 7), 4);
        assert_eq!(weighted_share(8, Normal, 7), 2);
        assert_eq!(weighted_share(8, Low, 7), 1);
        // Every weight equal: the equal share, whatever the weight.
        for n in 1..=12u32 {
            for w in [High, Normal, Low] {
                assert_eq!(weighted_share(8, w, n * units(w)), share(8, n as usize));
            }
        }
        // Low among many: still one slot.
        assert_eq!(weighted_share(8, Low, 4 + 2 * 7 + 1), 1);
    }

    /// Fewer slots than active repositories: every share rounds up to one, so only the rotation
    /// decides. It follows the weights, so over time a high repository starts twice as often as
    /// a normal one and a low one half as often, and every one of them keeps starting.
    #[test]
    fn scarce_slots_still_follow_the_weights() {
        let mut repos = keys(8, 10_000);
        repos[0].weight = RepoWeight::High;
        repos[7].weight = RepoWeight::Low;
        let mut turns = Turns::default();
        let mut starts = Vec::new();
        for _ in 0..200 {
            // Every worker ends before the next tick; three slots for eight repositories.
            for r in &mut repos {
                r.running = 0;
            }
            starts.extend(tick(&mut repos, &mut turns, 3).starts);
        }
        let count = per_repo(&repos, &starts);
        let normal = count[3];
        assert!(
            count[1..7].iter().all(|&c| c.abs_diff(normal) <= 1),
            "{count:?}"
        );
        assert!(
            count[0].abs_diff(2 * normal) <= 2,
            "high twice normal: {count:?}"
        );
        assert!(
            count[7].abs_diff(normal / 2) <= 2,
            "low half normal: {count:?}"
        );
    }

    /// A repository that had no ready work for a while gets no run of starts when it returns:
    /// it joins the rotation where it stands.
    #[test]
    fn a_returning_repository_takes_its_turn_without_catching_up() {
        let mut repos = keys(3, 50);
        repos[2].ready = 0;
        let mut turns = Turns::default();
        for _ in 0..30 {
            for r in &mut repos {
                r.running = 0;
            }
            tick(&mut repos, &mut turns, 1);
        }
        repos[2].ready = 50;
        let mut starts = Vec::new();
        for _ in 0..6 {
            for r in &mut repos {
                r.running = 0;
            }
            starts.extend(tick(&mut repos, &mut turns, 1).starts);
        }
        assert_eq!(per_repo(&repos, &starts), vec![2, 2, 2], "{starts:?}");
    }

    /// Every repository on the same weight plans exactly as before (#2363): the same starts and
    /// held repositories for every weight, here over the earlier tests' shapes.
    #[test]
    fn one_weight_for_all_plans_as_before() {
        for weight in [RepoWeight::High, RepoWeight::Low] {
            for n in 1..=9 {
                for ready in [1, 3, 20] {
                    let mut plain = keys(n, ready);
                    plain[0].running = 1;
                    plain[n - 1].best_score = 7;
                    if n > 2 {
                        plain[1].urgent = 1;
                        plain[2].deadline = Deadline::soon(-1, 9, ready, 14);
                    }
                    let same: Vec<Demand> = plain
                        .iter()
                        .map(|r| Demand {
                            weight,
                            ..r.clone()
                        })
                        .collect();
                    // The same history, each with its own weight's strides.
                    let mut plain_turns = Turns::default();
                    plain_turns.started("a/r0", RepoWeight::Normal, &[]);
                    let mut same_turns = Turns::default();
                    same_turns.started("a/r0", weight, &[]);
                    for free in [1, 4, 7] {
                        assert_eq!(
                            plan(&plain, &plain_turns, free, MAX),
                            plan(&same, &same_turns, free, MAX),
                            "{weight:?}, {n} repos, {ready} ready, {free} free"
                        );
                    }
                }
            }
        }
    }

    /// High against normal against low with eight slots (#2363): shares 4, 2 and 1 of 7 units;
    /// the high one starts first and takes the leftover slot.
    #[test]
    fn high_normal_and_low_split_eight_slots_by_weight() {
        let repos = vec![
            weighted("a/low", 0, 10, RepoWeight::Low),
            weighted("a/normal", 0, 10, RepoWeight::Normal),
            weighted("a/high", 0, 10, RepoWeight::High),
        ];
        let plan = plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(per_repo(&repos, &plan.starts), [1, 2, 5]);
        assert_eq!(&plan.starts[..3], ["a/high", "a/normal", "a/low"]);
        assert!(plan.held.is_empty());
        // Two high, two normal, two low: 12 units, shares 2, 1 and 1 (at least one).
        let repos = vec![
            weighted("a/h1", 0, 10, RepoWeight::High),
            weighted("a/h2", 0, 10, RepoWeight::High),
            weighted("a/n1", 0, 10, RepoWeight::Normal),
            weighted("a/n2", 0, 10, RepoWeight::Normal),
            weighted("a/l1", 0, 10, RepoWeight::Low),
            weighted("a/l2", 0, 10, RepoWeight::Low),
        ];
        let plan = super::plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(per_repo(&repos, &plan.starts), [2, 2, 1, 1, 1, 1]);
    }

    /// A low repository with ready work keeps at least one slot (#2363), even among many of
    /// higher weight, and under load it comes back within the rotation.
    #[test]
    fn a_low_repository_with_work_keeps_a_slot() {
        let mut repos = vec![weighted("a/high", 0, 100, RepoWeight::High)];
        repos.extend((0..6).map(|i| repo(&format!("a/n{i}"), 0, 100)));
        repos.push(weighted("a/low", 0, 100, RepoWeight::Low));
        let mut turns = Turns::default();
        let mut running: std::collections::VecDeque<String> =
            tick(&mut repos, &mut turns, MAX).starts.into();
        assert_eq!(repos.iter().map(|r| r.running).sum::<u32>(), MAX);
        for round in 0..40 {
            let done = running.pop_front().unwrap();
            repos.iter_mut().find(|r| r.key == done).unwrap().running -= 1;
            let plan = tick(&mut repos, &mut turns, MAX);
            assert_eq!(plan.starts.len(), 1, "round {round}: no slot idles");
            running.extend(plan.starts.iter().cloned());
            assert!(
                repos.iter().all(|r| r.running >= 1),
                "round {round}: {repos:?}"
            );
        }
        // Next to one high repository only, it still gets its one slot of eight.
        let repos = vec![
            weighted("a/high", 0, 10, RepoWeight::High),
            weighted("a/low", 0, 10, RepoWeight::Low),
        ];
        let plan = plan(&repos, &Turns::default(), MAX, MAX);
        // 5 units: high 6, low 1; the leftover slot by running per weight goes to high.
        assert_eq!(per_repo(&repos, &plan.starts), [7, 1]);
    }

    /// The rotation guarantee of #1511, weighted (#2363): under load, one slot freeing per tick,
    /// every repository keeps its weighted share, none waits longer than a round of starts, and
    /// a repository without ready work holds nothing.
    #[test]
    fn weighted_round_robin_keeps_every_repository_at_its_share() {
        let mut repos = vec![
            weighted("a/high", 0, 1_000, RepoWeight::High),
            repo("a/normal", 0, 1_000),
            weighted("a/low", 0, 1_000, RepoWeight::Low),
            weighted("a/waiting", 0, 0, RepoWeight::High),
        ];
        repos[1].best_score = 1_000;
        let mut turns = Turns::default();
        let first = tick(&mut repos, &mut turns, 7);
        assert_eq!(&first.starts[..3], ["a/high", "a/normal", "a/low"]);
        let mut running: std::collections::VecDeque<String> = first.starts.into();
        let mut starts: BTreeMap<String, u32> = BTreeMap::new();
        for round in 0..140 {
            let done = running.pop_front().unwrap();
            repos.iter_mut().find(|r| r.key == done).unwrap().running -= 1;
            let plan = tick(&mut repos, &mut turns, 7);
            assert_eq!(plan.starts.len(), 1, "round {round}: no slot idles");
            *starts.entry(plan.starts[0].clone()).or_default() += 1;
            running.extend(plan.starts.iter().cloned());
            // 7 slots, 7 units: exactly 4, 2 and 1 at every moment.
            let counts: Vec<u32> = repos.iter().map(|r| r.running).collect();
            assert_eq!(counts, [4, 2, 1, 0], "round {round}");
        }
        // Starts follow the weights: each finished worker is replaced in its own repository.
        assert_eq!(starts["a/high"], 80);
        assert_eq!(starts["a/normal"], 40);
        assert_eq!(starts["a/low"], 20);
        // With a leftover slot (8 of 7 units) it rotates by running per weight: high, normal
        // and low stay within one start of their weighted share.
        let mut repos = vec![
            weighted("a/high", 0, 1_000, RepoWeight::High),
            repo("a/normal", 0, 1_000),
            weighted("a/low", 0, 1_000, RepoWeight::Low),
        ];
        let mut turns = Turns::default();
        let mut running: std::collections::VecDeque<String> =
            tick(&mut repos, &mut turns, MAX).starts.into();
        for round in 0..120 {
            let done = running.pop_front().unwrap();
            repos.iter_mut().find(|r| r.key == done).unwrap().running -= 1;
            let plan = tick(&mut repos, &mut turns, MAX);
            assert_eq!(plan.starts.len(), 1, "round {round}: no slot idles");
            running.extend(plan.starts.iter().cloned());
            let counts: Vec<u32> = repos.iter().map(|r| r.running).collect();
            for (count, share) in counts.iter().zip([4, 2, 1]) {
                assert!(
                    (share..=share + 1).contains(count),
                    "round {round}: {counts:?}"
                );
            }
        }
    }

    /// The wait names the repository of the higher weight only where the weight is the cause
    /// (#2363), and never a low one.
    #[test]
    fn a_held_repository_names_the_favored_one_only_when_the_weight_is_why() {
        // 8 slots, high and normal: shares 5 and 2 (equal 4). normal runs its 2, high is below.
        let repos = vec![
            weighted("a/high", 3, 10, RepoWeight::High),
            repo("a/normal", 2, 10),
        ];
        let plan = plan(&repos, &Turns::default(), 0, MAX);
        assert_eq!(plan.held, ["a/normal"]);
        assert_eq!(
            plan.favored.get("a/normal").map(String::as_str),
            Some("a/high")
        );
        // Equal weights: held the same way at the equal share, but nobody has precedence.
        let repos = vec![repo("a/one", 4, 10), repo("a/two", 3, 10)];
        let plan = super::plan(&repos, &Turns::default(), 0, MAX);
        assert_eq!(plan.held, ["a/one"]);
        assert!(plan.favored.is_empty());
        // A normal one held next to a low one waits for its share, not for the low one.
        let repos = vec![
            repo("a/normal", 5, 10),
            weighted("a/low", 0, 10, RepoWeight::Low),
        ];
        let plan = super::plan(&repos, &Turns::default(), 0, MAX);
        assert_eq!(plan.held, ["a/normal"]);
        assert!(
            plan.favored.is_empty(),
            "a low repository has no precedence"
        );
        // A low one held next to a normal one names the normal one.
        let repos = vec![
            repo("a/normal", 4, 10),
            weighted("a/low", 2, 10, RepoWeight::Low),
            repo("a/other", 2, 10),
        ];
        // 5 units: normal 3, low 1, other 3; equal 2. normal is above, other below its 3.
        let plan = super::plan(&repos, &Turns::default(), 0, MAX);
        assert_eq!(plan.held, ["a/normal", "a/low"]);
        assert_eq!(
            plan.favored.get("a/low").map(String::as_str),
            Some("a/other")
        );
        assert_eq!(plan.favored.get("a/normal"), None, "same weight as other");
        // A high one below its share but under the equal share too: equal weights would hold
        // normal as well, unless normal itself is below the equal share.
        let repos = vec![
            weighted("a/high", 1, 10, RepoWeight::High),
            repo("a/normal", 4, 10),
            repo("a/third", 3, 10),
        ];
        // 8 units: high 4, normal 2, third 2; equal 2. high (1 < 2) would want a slot anyway.
        let plan = super::plan(&repos, &Turns::default(), 0, MAX);
        assert_eq!(plan.held, ["a/normal", "a/third"]);
        assert!(plan.favored.is_empty());
    }

    /// Weights and a release behind its date (#1850, #2363): the release keeps its extra slots
    /// bounded so every other repository keeps one; the shares the others fill to are weighted.
    #[test]
    fn a_pressed_release_with_weighted_repositories() {
        let repos = vec![
            due("a/hot", 10, -1, 20),
            weighted("a/high", 0, 10, RepoWeight::High),
            repo("a/normal", 0, 10),
            weighted("a/low", 0, 10, RepoWeight::Low),
        ];
        let plan = plan(&repos, &Turns::default(), MAX, MAX);
        // 9 units: hot (normal) 1, high 3, normal 1, low 1; room 8 - 3 = 5 for hot.
        // First slots for all four (high first among the rest), then hot to its need, then
        // high fills up to its share: 8 slots, nothing left for the leftover.
        assert_eq!(per_repo(&repos, &plan.starts), [5, 1, 1, 1]);
        assert_eq!(plan.starts[0], "a/hot");
        assert_eq!(&plan.starts[1..4], ["a/high", "a/normal", "a/low"]);
        assert_eq!(plan.pressed, ["a/hot"]);
        // high waits below its share for the release; that, not a weight, is named.
        assert!(plan.held.contains(&"a/high".to_owned()));
        // With ten slots the extra two fill high's share.
        let plan = super::plan(&repos, &Turns::default(), 10, 10);
        // 10 slots: hot 1, high 4, normal 1, low 1 (rounded down, at least one); room 7.
        assert_eq!(per_repo(&repos, &plan.starts), [7, 1, 1, 1]);
        // A high release behind its date keeps its weighted share as its floor.
        let mut repos = repos;
        repos[0].weight = RepoWeight::High;
        repos[0].deadline = Some(Deadline {
            days: 2,
            open: 9,
            ready: 9,
        });
        // 11 units: hot 2, high 2, normal 1, low 1 (rounded down from 8 × 4 ÷ 11); need 3.
        // First slots, hot to 3, high to 2; the leftover slot goes to the due release first.
        let plan = super::plan(&repos, &Turns::default(), MAX, MAX);
        assert_eq!(plan.pressed, ["a/hot"]);
        assert_eq!(per_repo(&repos, &plan.starts), [4, 2, 1, 1]);
    }

    /// The weighted example of `docs/orchestrator/queue-order.md` ("Worked example: eight slots,
    /// three weights"); keep both in step.
    #[test]
    fn docs_queue_order_weight_example() {
        let mut repos = vec![
            weighted("a/app", 0, 10, RepoWeight::High),
            repo("a/api", 0, 10),
            repo("a/docs", 0, 10),
            weighted("a/site", 0, 10, RepoWeight::Low),
        ];
        // 4 + 2 + 2 + 1 = 9 units.
        let shares: Vec<u32> = repos
            .iter()
            .map(|r| weighted_share(8, r.weight, 9))
            .collect();
        assert_eq!(shares, [3, 1, 1, 1]);
        let mut turns = Turns::default();
        let first = tick(&mut repos, &mut turns, 8);
        assert_eq!(
            first.starts,
            [
                "a/app", "a/api", "a/docs", "a/site", "a/app", "a/app", "a/api", "a/docs"
            ]
        );
        assert_eq!(per_repo(&repos, &first.starts), [3, 2, 2, 1]);
        assert!(first.held.is_empty());
        // A worker of docs ends: all are at their share; the leftover slot goes to app (3 + 1
        // over 2 ties with docs' 1 + 1 over 1, and app's last start is older).
        repos[2].running -= 1;
        assert_eq!(tick(&mut repos, &mut turns, 8).starts, ["a/app"]);
        // A worker of site ends: site is below its share of 1 and gets it back first.
        repos[3].running -= 1;
        assert_eq!(tick(&mut repos, &mut turns, 8).starts, ["a/site"]);
        // Two workers of app end while app has no ready issue: the leftover slots go to docs
        // (1 + 1 over 1) and then api (its last start is older than docs').
        repos[0].running -= 2;
        let ready = std::mem::replace(&mut repos[0].ready, 0);
        assert_eq!(tick(&mut repos, &mut turns, 8).starts, ["a/docs", "a/api"]);
        assert_eq!(
            repos.iter().map(|r| r.running).collect::<Vec<_>>(),
            [2, 3, 2, 1]
        );
        // app has ready issues again with every slot full: it is below its share, the others
        // wait for it and say so.
        repos[0].ready = ready;
        let plan = super::plan(&repos, &turns, 0, 8);
        assert_eq!(plan.held, ["a/api", "a/docs", "a/site"]);
        for key in ["a/api", "a/docs", "a/site"] {
            assert_eq!(
                plan.favored.get(key).map(String::as_str),
                Some("a/app"),
                "{key}"
            );
        }
        // The next slot that frees, here at api, goes to app.
        repos[1].running -= 1;
        assert_eq!(tick(&mut repos, &mut turns, 8).starts, ["a/app"]);
    }

    #[test]
    fn nothing_active_plans_nothing() {
        let plan = plan(&keys(3, 0), &Turns::default(), MAX, MAX);
        assert_eq!(plan, Plan::default());
    }
}
