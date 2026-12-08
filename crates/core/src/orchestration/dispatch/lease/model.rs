//! Model check of the lease and dispatch protocol (#2345): every order of the steps below, run
//! against the real [`LeaseStore`] functions, breadth first and without repeating a state. A test
//! runs only the paths someone thought of; this one runs all of them up to the limits in
//! [`Limits`]. What it does not cover is listed in `docs/verification.md`.
//!
//! The promise it checks: one issue never has more than one worker that may act for it, and a
//! delivery of an older attempt never replaces the one of a newer attempt. The rules, one
//! sentence each (the check names them when one breaks):
//!
//! - **forge-claim**: only the first concurrent claim wins and remains current after withdrawal.
//! - **one-worker**: at most one running worker may deliver for the issue (a local worker its
//!   dispatcher supervises, a satellite worker whose delivery the lease takes).
//! - **one-supervised**: the dispatcher supervises at most one running worker of the issue.
//! - **hand-over**: a lease leaves its worker only when it was abandoned (expired longer than the
//!   grace period ago), when that worker has ended, or when it is a local lease whose dispatcher
//!   process is gone.
//! - **owner**: a lease gets a new owner only when its owner process is gone.
//! - **delivery-run**: a delivery lands on the forge only for the run that holds the lease.
//! - **newest-wins**: no delivery of an older attempt lands after one of a newer attempt.
//! - **pre-checks**: `may_take_over` and `held` say exactly what `take_over` and `acquire` do.
//!
//! Actors: the clock (time passes), the dispatcher of this machine (starts attempts, renews and
//! releases leases in its rounds or hangs and skips them, notices a worker's end, crashes and
//! restarts with a new process id, adopts workers of its predecessor), the workers (end at any time,
//! deliver), the satellite (one worker slot for the issue, reachable or not, its deliveries on
//! their way in any order) and the forge (the deliveries it took, in order).

mod forge;

use super::{LeaseError, LeaseOwner, LeaseStore, WorktreeLease};
use crate::orchestration::dispatch::remote_runs::dead_remote;
use crate::orchestration::dispatch::satellite::{LeaseAction, lease_action};
use std::collections::{HashSet, VecDeque};
use std::fmt::Write as _;
use std::hash::Hash;

const ISSUE: &str = "acc/o/r#1";
const BRANCH: &str = "gitoodo/1-x";
const LOCAL: &str = "local";
const SAT: &str = "sat";
const MACHINE: &str = "mac";
const TTL: u64 = 2;
const GRACE: u64 = 2;

/// How far the check looks; each bound keeps the state space (and the run time) small.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Limits {
    /// The clock stops here.
    last_second: i64,
    /// Attempts on the issue (worker `w0`, `w1`, … with run `r-0`, `r-1`, …).
    attempts: usize,
    /// Dispatcher processes: the first one plus its restarts.
    processes: u32,
}

const LIMITS: Limits = Limits {
    last_second: 8,
    attempts: 2,
    processes: 2,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Host {
    Local,
    Sat,
}

impl Host {
    fn name(self) -> &'static str {
        match self {
            Self::Local => LOCAL,
            Self::Sat => SAT,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Attempt {
    host: Host,
    /// The worker process runs.
    alive: bool,
    /// A local worker's run file is there (`dispatcher_takeover.rs`).
    record: bool,
    /// The dispatcher process that supervises it.
    supervisor: Option<u32>,
    /// It delivered (once is enough to find every order).
    sent: bool,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct World {
    limits: Limits,
    now: i64,
    /// The lease file.
    store: LeaseStore,
    /// The process id of the running dispatcher; one at a time (the dispatcher lock).
    dispatcher: Option<u32>,
    /// The id the next dispatcher process gets.
    next_pid: u32,
    /// The id of an ended dispatcher belongs to another process now.
    reused: bool,
    attempts: Vec<Attempt>,
    sat_up: bool,
    /// The worker the satellite runs for the issue (it refuses a second one).
    sat_slot: Option<usize>,
    /// Satellite deliveries on their way to the main host.
    on_the_way: Vec<usize>,
    /// A satellite delivery authorized by `delivery_fits` whose push to the forge is still in
    /// flight on the main host (one per satellite subscription).
    pushing: Option<usize>,
    /// The deliveries the forge took, oldest first.
    forge: Vec<usize>,
}

fn worker(i: usize) -> String {
    format!("w{i}")
}

fn run(i: usize) -> String {
    format!("r-{i}")
}

fn index_of(worker: &str) -> Option<usize> {
    worker.strip_prefix('w')?.parse().ok()
}

fn owner(pid: u32) -> LeaseOwner {
    LeaseOwner {
        machine: MACHINE.to_owned(),
        pid,
        started_at: i64::from(pid) * 1000,
    }
}

fn lease_of(i: usize, host: Host, pid: u32) -> WorktreeLease {
    WorktreeLease {
        work: ISSUE.to_owned(),
        host: host.name().to_owned(),
        worker: worker(i),
        branch: BRANCH.to_owned(),
        worktree: "/w/1".to_owned(),
        acquired_at: 0,
        renewed_at: 0,
        expires_at: 0,
        run_id: run(i),
        owner: Some(owner(pid)),
    }
}

impl World {
    fn start(limits: Limits) -> Self {
        Self {
            limits,
            now: 0,
            store: LeaseStore::default(),
            dispatcher: Some(1),
            next_pid: 2,
            reused: false,
            attempts: Vec::new(),
            sat_up: true,
            sat_slot: None,
            on_the_way: Vec::new(),
            pushing: None,
            forge: Vec::new(),
        }
    }

    /// What `process_alive` answers for `pid`: the running dispatcher, or an ended one's id that
    /// another process uses now.
    fn alive(&self, pid: u32) -> bool {
        self.dispatcher == Some(pid) || (self.reused && pid < self.next_pid)
    }

    /// The truth behind `alive`: the dispatcher process of `owner` still runs.
    fn owner_runs(&self, owner: Option<&LeaseOwner>) -> bool {
        owner.is_some_and(|o| self.dispatcher == Some(o.pid) && *o == self::owner(o.pid))
    }

    /// Whether worker `i` may deliver now.
    fn may_deliver(&self, i: usize) -> bool {
        let a = &self.attempts[i];
        a.alive
            && match a.host {
                Host::Local => self.dispatcher.is_some() && a.supervisor == self.dispatcher,
                Host::Sat => {
                    self.sat_slot == Some(i)
                        && self.store.delivery_fits(SAT, ISSUE, BRANCH, Some(&run(i)))
                }
            }
    }

    /// Abandoned by the rule's own reckoning, not by [`super::WorktreeLease::state`].
    fn abandoned(&self, lease: &WorktreeLease) -> bool {
        self.now >= lease.expires_at + i64::try_from(GRACE).unwrap_or(i64::MAX)
    }

    fn summary(&self) -> String {
        let lease = self.store.get(ISSUE).map_or("none".to_owned(), |l| {
            format!(
                "{} on {} until {} owner {}",
                l.worker,
                l.host,
                l.expires_at,
                l.owner
                    .as_ref()
                    .map_or("-".to_owned(), |o| o.pid.to_string())
            )
        });
        let workers = self
            .attempts
            .iter()
            .enumerate()
            .map(|(i, a)| {
                format!(
                    "w{i}@{}{}{}",
                    a.host.name(),
                    if a.alive { "" } else { " ended" },
                    a.supervisor.map(|p| format!(" by {p}")).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "t={} dispatcher={} lease=[{lease}] workers=[{workers}] satellite={} on-the-way={:?} pushing={:?} forge={:?}",
            self.now,
            self.dispatcher.map_or("down".to_owned(), |p| p.to_string()),
            if self.sat_up { "up" } else { "down" },
            self.on_the_way,
            self.pushing,
            self.forge
        )
    }
}

type Step = (String, World);

/// Every step one actor can take from `w`.
fn steps(w: &World) -> Vec<Step> {
    let mut out = Vec::new();
    clock(w, &mut out);
    if let Some(pid) = w.dispatcher {
        dispatcher(w, pid, &mut out);
    } else if w.next_pid <= w.limits.processes {
        restart(w, &mut out);
    }
    for i in 0..w.attempts.len() {
        workers(w, i, &mut out);
    }
    let mut toggled = w.clone();
    toggled.sat_up = !w.sat_up;
    out.push((
        format!(
            "satellite {}",
            if w.sat_up {
                "unreachable"
            } else {
                "reachable again"
            }
        ),
        toggled,
    ));
    out
}

fn clock(w: &World, out: &mut Vec<Step>) {
    if w.now < w.limits.last_second {
        let mut later = w.clone();
        later.now += 1;
        out.push(("time passes".into(), later));
    }
}

/// One round of `renew_leases`: the local workers' leases are renewed, the satellite leases
/// follow `lease_action` (`apply_satellite_leases`). A dispatcher that hangs skips rounds.
fn lease_round(w: &World, pid: u32, out: &mut Vec<Step>) {
    let mut next = w.clone();
    for (i, a) in w.attempts.iter().enumerate() {
        if a.host == Host::Local && a.supervisor == Some(pid) {
            let _ = next.store.renew(ISSUE, &worker(i), w.now, TTL);
        }
    }
    let remote: Vec<WorktreeLease> = w
        .store
        .iter()
        .filter(|l| l.host != LOCAL)
        .cloned()
        .collect();
    for lease in remote {
        let i = index_of(&lease.worker).filter(|&i| i < w.attempts.len());
        let listed = i.is_some() && w.sat_slot == i;
        let tracked = i.is_some_and(|i| w.attempts[i].supervisor == Some(pid));
        let action = lease_action(w.sat_up, listed, lease.state(w.now, GRACE));
        match action {
            LeaseAction::Release if tracked && w.sat_up => {
                let _ = next.store.renew(&lease.work, &lease.worker, w.now, TTL);
            }
            LeaseAction::Renew => {
                let _ = next.store.renew(&lease.work, &lease.worker, w.now, TTL);
            }
            LeaseAction::Release => {
                if matches!(
                    next.store.release(&lease.work, None),
                    Err(LeaseError::Held(_))
                ) {
                    let _ = next.store.renew(&lease.work, &lease.worker, w.now, TTL);
                    continue;
                }
                if let Some(i) = i {
                    next.attempts[i].supervisor = None;
                }
            }
            LeaseAction::Keep | LeaseAction::Wait => {}
        }
    }
    if next != *w {
        out.push(("dispatcher's lease round".into(), next));
    }
}

fn dispatcher(w: &World, pid: u32, out: &mut Vec<Step>) {
    let busy = w.attempts.iter().any(|a| a.supervisor == Some(pid));
    if !busy && w.attempts.len() < w.limits.attempts {
        for host in [Host::Local, Host::Sat] {
            start(w, pid, host, out);
        }
    }
    lease_round(w, pid, out);
    for (i, a) in w.attempts.iter().enumerate() {
        if a.supervisor == Some(pid) && !a.alive && (a.host == Host::Local || w.sat_up) {
            let mut next = w.clone();
            if matches!(
                next.store.release(ISSUE, Some(&worker(i))),
                Err(LeaseError::Held(_))
            ) {
                continue;
            }
            next.attempts[i].supervisor = None;
            next.attempts[i].record = false;
            out.push((format!("dispatcher notices the end of w{i}"), next));
        }
        if a.host == Host::Sat && w.sat_up && w.sat_slot == Some(i) && a.supervisor != Some(pid) {
            adopt(w, pid, i, out);
        }
    }
    if let Some(i) = w.pushing {
        let mut next = w.clone();
        next.pushing = None;
        next.store.pushing.clear();
        next.forge.push(i);
        out.push((
            format!("main host finishes pushing the delivery of w{i}"),
            next,
        ));
    } else {
        for (k, &i) in w.on_the_way.iter().enumerate() {
            let mut next = w.clone();
            next.on_the_way.remove(k);
            for id in [Some(run(i)), None] {
                let mut arrival = next.clone();
                if w.store.delivery_fits(SAT, ISSUE, BRANCH, id.as_deref()) {
                    arrival.pushing = Some(i);
                    arrival.store.hold_for_push(ISSUE);
                    out.push((
                        format!("main host authorizes the delivery of w{i} ({id:?})"),
                        arrival,
                    ));
                } else {
                    out.push((
                        format!("main host refuses the delivery of w{i} ({id:?})"),
                        arrival,
                    ));
                }
            }
        }
    }
    let mut crashed = w.clone();
    crashed.dispatcher = None;
    crashed.on_the_way.clear();
    crashed.pushing = None;
    crashed.store.pushing.clear();
    for a in &mut crashed.attempts {
        a.supervisor = None;
    }
    out.push((
        format!("dispatcher {pid} crashes (local workers live on)"),
        crashed,
    ));
}

fn start(w: &World, pid: u32, host: Host, out: &mut Vec<Step>) {
    let i = w.attempts.len();
    let mut next = w.clone();
    if next
        .store
        .acquire(lease_of(i, host, pid), w.now, TTL, GRACE)
        .is_err()
    {
        return;
    }
    if host == Host::Sat && (!w.sat_up || w.sat_slot.is_some()) {
        // The satellite refuses the start (or cannot be reached): the lease goes again.
        let _ = next.store.release(ISSUE, Some(&worker(i)));
        out.push((
            "dispatcher starts on the satellite, which refuses".into(),
            next,
        ));
        return;
    }
    next.attempts.push(Attempt {
        host,
        alive: true,
        record: host == Host::Local,
        supervisor: Some(pid),
        sent: false,
    });
    if host == Host::Sat {
        next.sat_slot = Some(i);
    }
    out.push((format!("dispatcher starts w{i} on {}", host.name()), next));
}

/// `adopt_unrecorded`/`adopt_remote`: a satellite worker of an ended dispatcher is taken over.
fn adopt(w: &World, pid: u32, i: usize, out: &mut Vec<Step>) {
    let me = owner(pid);
    let dead = dead_remote(w.store.iter(), LOCAL, &me, |p| w.alive(p));
    let Some(mut lease) = dead
        .into_iter()
        .find(|l| l.worker == worker(i) && l.host == SAT)
    else {
        return;
    };
    lease.owner = Some(me);
    let mut next = w.clone();
    if next.store.take_over(lease, w.now, TTL, GRACE).is_ok() {
        next.attempts[i].supervisor = Some(pid);
        out.push((
            format!("dispatcher {pid} adopts w{i} on the satellite"),
            next,
        ));
    }
}

/// A new dispatcher process: takes over the local workers it has run files of, kills the rest,
/// then frees the local leases of gone processes (`take_over_workers`, `release_dead_leases`).
fn restart(w: &World, out: &mut Vec<Step>) {
    let reuse = if w.next_pid > 1 {
        vec![false, true]
    } else {
        vec![false]
    };
    for reused in reuse {
        let pid = w.next_pid;
        let mut next = w.clone();
        next.dispatcher = Some(pid);
        next.next_pid += 1;
        next.reused = reused;
        for i in 0..w.attempts.len() {
            if w.attempts[i].host != Host::Local || !w.attempts[i].record {
                continue;
            }
            let may = next.store.may_take_over(ISSUE, &worker(i), w.now, GRACE);
            let owned = may
                && next
                    .store
                    .take_over(lease_of(i, Host::Local, pid), w.now, TTL, GRACE)
                    .is_ok();
            let a = &mut next.attempts[i];
            if owned {
                a.supervisor = Some(pid);
            } else {
                a.alive = false;
                a.record = false;
            }
        }
        let me = owner(pid);
        let snapshot = next.clone();
        for key in snapshot.store.dead_local(LOCAL, &me, |p| snapshot.alive(p)) {
            let _ = next.store.release(&key, None);
        }
        let how = if reused { ", the old id is reused" } else { "" };
        out.push((format!("dispatcher {pid} starts{how}"), next));
    }
}

fn workers(w: &World, i: usize, out: &mut Vec<Step>) {
    let a = &w.attempts[i];
    if !a.alive {
        return;
    }
    let mut ended = w.clone();
    ended.attempts[i].alive = false;
    if w.sat_slot == Some(i) {
        ended.sat_slot = None;
    }
    out.push((format!("w{i} ends"), ended));
    if a.sent {
        return;
    }
    match a.host {
        Host::Local if w.may_deliver(i) => {
            let mut next = w.clone();
            next.attempts[i].sent = true;
            next.forge.push(i);
            out.push((format!("w{i} delivers through its dispatcher"), next));
        }
        Host::Sat if w.sat_slot == Some(i) && w.sat_up && w.dispatcher.is_some() => {
            let mut next = w.clone();
            next.attempts[i].sent = true;
            next.on_the_way.push(i);
            out.push((format!("w{i} hands its delivery to the satellite"), next));
        }
        _ => {}
    }
}

/// The rules that must hold in every state.
fn check_state(w: &World) -> Result<(), String> {
    let delivering = (0..w.attempts.len()).filter(|&i| w.may_deliver(i)).count();
    if delivering > 1 {
        return Err(format!("one-worker: {delivering} workers may deliver"));
    }
    if let Some(pid) = w.dispatcher {
        let supervised = w
            .attempts
            .iter()
            .filter(|a| a.alive && a.supervisor == Some(pid))
            .count();
        if supervised > 1 {
            return Err(format!(
                "one-supervised: dispatcher {pid} supervises {supervised} workers"
            ));
        }
    }
    if w.forge.windows(2).any(|p| p[1] < p[0]) {
        return Err(format!("newest-wins: forge took {:?}", w.forge));
    }
    for i in 0..=w.attempts.len() {
        let mut trial = w.store.clone();
        let may = w.store.may_take_over(ISSUE, &worker(i), w.now, GRACE);
        let did = trial
            .take_over(lease_of(i, Host::Local, 9), w.now, TTL, GRACE)
            .is_ok();
        if may != did {
            return Err(format!(
                "pre-checks: may_take_over says {may} for w{i}, take_over {did}"
            ));
        }
    }
    let mut trial = w.store.clone();
    let held = w.store.held(w.now, GRACE).contains(ISSUE);
    let taken = trial
        .acquire(
            lease_of(w.attempts.len(), Host::Local, 9),
            w.now,
            TTL,
            GRACE,
        )
        .is_ok();
    if held == taken {
        return Err(format!(
            "pre-checks: held says {held}, acquire took it: {taken}"
        ));
    }
    Ok(())
}

/// The rules about one step from `before` to `after`.
fn check_step(before: &World, after: &World) -> Result<(), String> {
    if let Some(old) = before.store.get(ISSUE) {
        let kept = after
            .store
            .get(ISSUE)
            .is_some_and(|l| l.worker == old.worker);
        let ended = index_of(&old.worker)
            .and_then(|i| before.attempts.get(i))
            .is_none_or(|a| !a.alive);
        let gone_owner = old.host == LOCAL && !before.owner_runs(old.owner.as_ref());
        if !kept && !before.abandoned(old) && !ended && !gone_owner {
            return Err(format!(
                "hand-over: the lease of running {} left it before it was abandoned",
                old.worker
            ));
        }
        if let Some(new) = after.store.get(ISSUE).filter(|l| l.worker == old.worker)
            && new.owner != old.owner
            && before.owner_runs(old.owner.as_ref())
        {
            return Err(format!(
                "owner: the lease of {} changed owner while it ran",
                old.worker
            ));
        }
    }
    if after.forge.len() > before.forge.len() {
        let i = after.forge[after.forge.len() - 1];
        let holder = before.store.get(ISSUE).map(|l| l.run_id.clone());
        if holder.as_deref() != Some(run(i).as_str()) {
            return Err(format!(
                "delivery-run: the forge took the delivery of {} while the lease is {holder:?}",
                run(i)
            ));
        }
    }
    Ok(())
}

/// A broken rule and the shortest way there.
struct Counterexample {
    rule: String,
    path: Vec<(String, String)>,
}

impl std::fmt::Display for Counterexample {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut text = format!("rule broken: {}\nshortest way there:\n", self.rule);
        for (n, (step, state)) in self.path.iter().enumerate() {
            let _ = writeln!(text, "{n:>3}. {step}\n     {state}");
        }
        f.write_str(&text)
    }
}

/// Breadth first over every state reachable from `start`; the first broken rule comes back with
/// the shortest path to it. Otherwise the number of distinct states. Each state is kept once,
/// while `check_step` runs for every edge, including transitions into an already-visited state.
fn explore(start: &World) -> Result<usize, Counterexample> {
    explore_with(start, steps, check_step, check_state, World::summary)
}

fn explore_with<S>(
    start: &S,
    next_steps: impl Fn(&S) -> Vec<(String, S)>,
    step_rule: impl Fn(&S, &S) -> Result<(), String>,
    state_rule: impl Fn(&S) -> Result<(), String>,
    summarize: impl Fn(&S) -> String,
) -> Result<usize, Counterexample>
where
    S: Clone + Eq + Hash,
{
    let trace = |parents: &[(usize, usize)], mut back: usize, last: usize| {
        let mut choices = vec![last];
        while back != 0 {
            let (parent, step) = parents[back];
            choices.push(step);
            back = parent;
        }
        choices.reverse();
        choices
    };
    let mut seen: HashSet<S> = HashSet::new();
    // Per state found: the state it came from and the number of its step there.
    let mut parents: Vec<(usize, usize)> = vec![(0, 0)];
    let mut queue = VecDeque::new();
    if let Err(rule) = state_rule(start) {
        return Err(report_with(start, rule, &[], &next_steps, &summarize));
    }
    seen.insert(start.clone());
    queue.push_back((0, start.clone()));
    while let Some((at, world)) = queue.pop_front() {
        for (n, (_, next)) in next_steps(&world).into_iter().enumerate() {
            if let Err(rule) = step_rule(&world, &next) {
                let choices = trace(&parents, at, n);
                return Err(report_with(start, rule, &choices, &next_steps, &summarize));
            }
            if seen.contains(&next) {
                continue;
            }
            if let Err(rule) = state_rule(&next) {
                let choices = trace(&parents, at, n);
                return Err(report_with(start, rule, &choices, &next_steps, &summarize));
            }
            let index = parents.len();
            parents.push((at, n));
            seen.insert(next.clone());
            queue.push_back((index, next));
        }
    }
    Ok(parents.len())
}

/// The counterexample of `rule`: the steps `choices` from `start`, replayed with their states.
fn report_with<S: Clone>(
    start: &S,
    rule: String,
    choices: &[usize],
    next_steps: &impl Fn(&S) -> Vec<(String, S)>,
    summarize: &impl Fn(&S) -> String,
) -> Counterexample {
    let mut world = start.clone();
    let mut path = vec![("start".to_owned(), summarize(&world))];
    for &n in choices {
        let Some((step, next)) = next_steps(&world).into_iter().nth(n) else {
            break;
        };
        path.push((step, summarize(&next)));
        world = next;
    }
    Counterexample { rule, path }
}

#[test]
fn every_order_of_the_lease_protocol_keeps_its_rules() {
    let started = std::time::Instant::now();
    match explore(&World::start(LIMITS)) {
        Ok(states) => {
            // The bounds must leave something to look at: far fewer states mean a step got lost.
            assert!(states > 10_000, "only {states} states explored");
            eprintln!("lease model: {states} states in {:?}", started.elapsed());
        }
        Err(counterexample) => panic!("{counterexample}"),
    }
}

/// Regression: `check_step` must run for every edge, even when the target state was already
/// reached by an earlier allowed transition.
#[test]
fn explore_checks_transitions_into_already_seen_states() {
    // 0 -> 2 (allowed, depth 1) visits 2 first; 0 -> 1 -> 2 (forbidden edge into already-seen 2)
    // must still be caught.
    let next_steps = |s: &u8| match *s {
        0 => vec![("safe to target".into(), 2), ("step to mid".into(), 1)],
        1 => vec![("forbidden to target".into(), 2)],
        _ => Vec::new(),
    };
    let step_rule = |before: &u8, after: &u8| {
        if (*before, *after) == (1, 2) {
            Err("edge-rule: 1 -> 2 is forbidden".into())
        } else {
            Ok(())
        }
    };
    let Err(counterexample) =
        explore_with(&0u8, next_steps, step_rule, |_| Ok(()), |s| s.to_string())
    else {
        panic!("the forbidden transition into an already-seen state was skipped");
    };
    assert!(
        counterexample.rule.starts_with("edge-rule"),
        "{counterexample}"
    );
    let steps: Vec<&str> = counterexample
        .path
        .iter()
        .map(|(s, _)| s.as_str())
        .collect();
    assert_eq!(steps, ["start", "step to mid", "forbidden to target"]);
}
