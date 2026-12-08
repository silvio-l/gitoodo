//! Placing and starting are two steps (#1423): a push round places one start after the other
//! (slot reserved, host chosen, issue claimed), but the starts themselves (copy, worktree,
//! worker) run side by side, so a second ready issue does not wait for the first one's copy and
//! spawn on a slow machine.
//!
//! * A start under way counts on its machine from the moment its slot is reserved
//!   ([`Launches::mark`]), so the next placement in the same round sees the machine as fuller,
//!   exactly as a finished start would.
//! * At most [`MAX_STARTS_PER_HOST`] starts run on one machine at a time; further ones wait for
//!   their turn there ([`Launches::permit`]), so SSH and the disk do not run over.
//! * Starts that touch the same copy of a repository on the same machine take turns
//!   ([`Launches::copy_lock`]): git refuses concurrent fetches and worktree cuts in one copy.
//! * Each start handles its own failure (the issue is flagged, its machine noted); a failed or
//!   slow start never stops the others ([`drive`]).
//! * The service's starts run next to its main loop, not inside a push round (#2105): a round
//!   hands its claims to the loop ([`Launches::queue`]) and ends once they are placed, so a copy
//!   of minutes to a worker machine holds back no worker's end and no next round. A start under
//!   way keeps its slot and its mark until it is done, so later rounds count it.

use futures_util::stream::{FuturesUnordered, StreamExt};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore, mpsc};

/// Starts that run on one machine at the same time; further starts there wait for a turn.
pub(super) const MAX_STARTS_PER_HOST: usize = 3;

/// The starts under way and what they take turns for.
#[derive(Default)]
pub(super) struct Launches {
    marks: MarkTable,
    next: Mutex<u64>,
    /// The turns of each machine ([`MAX_STARTS_PER_HOST`]).
    hosts: Mutex<HashMap<String, Arc<Semaphore>>>,
    /// One lock per copy of a repository.
    copies: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Where push rounds hand their claims when the main loop runs the starts (#2105); unset
    /// (tests, a round before the loop is set up), a round runs its starts itself.
    queue: std::sync::OnceLock<mpsc::UnboundedSender<Queued>>,
}

/// A claim for the main loop's starts, with the configuration its round placed it with.
pub(super) type Queued = (Arc<super::Config>, super::Claim);

/// Start id → the machine it runs on and, once claimed, its issue.
type MarkTable = Arc<Mutex<BTreeMap<u64, (String, Option<String>)>>>;

/// A start counted on its machine until dropped (the run then counts by itself, or its start
/// failed).
#[must_use = "the start stops counting on its machine as soon as the mark is dropped"]
pub(super) struct Mark {
    marks: MarkTable,
    id: u64,
}

impl Mark {
    /// The issue this start was claimed for: while it starts, its lease counts as a running
    /// worker's ([`Launches::starting_issue`]).
    pub(super) fn claimed(&self, issue: &str) {
        if let Some((_, slot)) = self
            .marks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&self.id)
        {
            *slot = Some(issue.to_owned());
        }
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        self.marks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

impl Launches {
    /// From now on push rounds hand their claims to `queue` (once; a second call changes nothing).
    pub(super) fn hand_to(&self, queue: mpsc::UnboundedSender<Queued>) {
        let _ = self.queue.set(queue);
    }

    /// Where the claims go, when the main loop runs the starts.
    pub(super) fn queue(&self) -> Option<&mpsc::UnboundedSender<Queued>> {
        self.queue.get()
    }

    /// Counts a start on `host` until the returned mark is dropped.
    pub(super) fn mark(&self, host: &str) -> Mark {
        let id = {
            let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            *next += 1;
            *next
        };
        self.marks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, (host.to_owned(), None));
        Mark {
            marks: Arc::clone(&self.marks),
            id,
        }
    }

    /// The starts under way on `host`.
    pub(super) fn starting_on(&self, host: &str) -> u32 {
        let marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        u32::try_from(marks.values().filter(|(h, _)| h == host).count()).unwrap_or(u32::MAX)
    }

    /// Whether `issue`'s start is under way (claimed, its worker not yet running). A start on a
    /// worker machine can take minutes (the copy); its lease must not be released meanwhile
    /// because the machine does not list the worker yet (#2105).
    pub(super) fn starting_issue(&self, issue: &str) -> bool {
        let marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        marks.values().any(|(_, i)| i.as_deref() == Some(issue))
    }

    /// A turn to start on `host`, waiting while [`MAX_STARTS_PER_HOST`] others start there.
    /// `None` only if the turns were closed, which never happens.
    pub(super) async fn permit(&self, host: &str) -> Option<OwnedSemaphorePermit> {
        self.permit_of(host, MAX_STARTS_PER_HOST).await
    }

    async fn permit_of(&self, host: &str, max: usize) -> Option<OwnedSemaphorePermit> {
        let turns = Arc::clone(
            self.hosts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(host.to_owned())
                .or_insert_with(|| Arc::new(Semaphore::new(max))),
        );
        turns.acquire_owned().await.ok()
    }

    /// The copy `copy` (a machine and a repository, or a folder here) for this start alone;
    /// another start on the same copy waits until the guard is dropped.
    pub(super) async fn copy_lock(&self, copy: &str) -> OwnedMutexGuard<()> {
        let lock = Arc::clone(
            self.copies
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(copy.to_owned())
                .or_default(),
        );
        lock.lock_owned().await
    }
}

/// The lock key of a copy on a worker machine: that machine and the repository.
pub(super) fn remote_copy(host: &str, repo: &str) -> String {
    format!("host:{host}:{repo}")
}

/// The lock key of a copy on this machine: its folder.
pub(super) fn local_copy(path: &std::path::Path) -> String {
    format!("local:{}", path.display())
}

/// The starts the main loop runs next to its other arms (#2105), side by side.
#[derive(Default)]
pub(super) struct Starting<'a> {
    running: FuturesUnordered<Pin<Box<dyn Future<Output = ()> + Send + 'a>>>,
}

impl<'a> Starting<'a> {
    pub(super) fn push(&mut self, start: Pin<Box<dyn Future<Output = ()> + Send + 'a>>) {
        self.running.push(start);
    }

    /// Ends when one of the starts is done; never while none runs.
    pub(super) async fn next(&mut self, beat: Option<&gitoodo_core::watchdog::Heartbeat>) {
        if super::chores::polled("start", beat, std::pin::pin!(self.running.next()))
            .await
            .is_none()
        {
            std::future::pending::<()>().await;
        }
    }

    /// Every start to its end (the service stops: no start is cut off halfway).
    pub(super) async fn finish(mut self) {
        while self.running.next().await.is_some() {}
    }
}

/// Runs `launch` for every claim from `claims` as soon as it comes, side by side with the
/// earlier ones, until the sender is gone and every launch has ended. A launch handles its own
/// failure; the others go on regardless.
pub(super) async fn drive<T, F, Fut>(mut claims: mpsc::UnboundedReceiver<T>, launch: F)
where
    F: Fn(T) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut running = FuturesUnordered::new();
    loop {
        tokio::select! {
            claim = claims.recv() => match claim {
                Some(claim) => running.push(launch(claim)),
                None => break,
            },
            Some(()) = running.next(), if !running.is_empty() => {}
        }
    }
    while running.next().await.is_some() {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The 2026-11-20 case: the first start takes long (copy and spawn on a slow machine); the
    /// second ready issue's start begins at once, not after it.
    #[tokio::test]
    async fn a_second_start_does_not_wait_for_the_first() {
        let (tx, rx) = mpsc::unbounded_channel();
        let began = Mutex::new(Vec::new());
        let t0 = Instant::now();
        let claims = async {
            let tx = tx;
            tx.send(Duration::from_millis(800)).unwrap();
            tx.send(Duration::from_millis(10)).unwrap();
        };
        let launches = drive(rx, |took| {
            let began = &began;
            async move {
                began.lock().unwrap().push(t0.elapsed());
                tokio::time::sleep(took).await;
            }
        });
        tokio::join!(claims, launches);
        let began = began.into_inner().unwrap();
        assert_eq!(began.len(), 2);
        assert!(
            began[1] < Duration::from_millis(200),
            "the second start waited {:?}",
            began[1]
        );
        assert!(
            t0.elapsed() < Duration::from_millis(1500),
            "not side by side"
        );
    }

    /// #2105: the main loop's shape. A start that takes long (a copy of minutes to a worker
    /// machine) runs next to the loop: a worker's end and the next round's claim are handled at
    /// once, and the service's stop still lets the start finish.
    #[tokio::test]
    async fn a_slow_start_holds_back_no_exit_and_no_next_claim() {
        let (claims, mut claimed) = mpsc::unbounded_channel::<Duration>();
        let (exits, mut exited) = mpsc::unbounded_channel::<&str>();
        let done = Arc::new(Mutex::new(Vec::new()));
        let mut starting = Starting::default();
        claims.send(Duration::from_secs(2)).unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            exits.send("local").unwrap();
            claims.send(Duration::from_millis(10)).unwrap();
        });
        let t0 = Instant::now();
        let mut handled = Vec::new();
        while handled.len() < 2 || done.lock().unwrap().is_empty() {
            tokio::select! {
                Some(took) = claimed.recv() => {
                    let done = Arc::clone(&done);
                    starting.push(Box::pin(async move {
                        tokio::time::sleep(took).await;
                        done.lock().unwrap().push(took);
                    }));
                }
                Some(exit) = exited.recv() => handled.push((exit, t0.elapsed())),
                () = starting.next(None) => handled.push(("start", t0.elapsed())),
            }
        }
        assert_eq!(handled[0].0, "local");
        assert!(handled[0].1 < Duration::from_millis(500), "{handled:?}");
        assert_eq!(*done.lock().unwrap(), [Duration::from_millis(10)]);
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "the second start waited"
        );
        starting.finish().await;
        assert_eq!(done.lock().unwrap().len(), 2, "the slow start ended");
    }

    /// Claims that come while earlier starts still run begin at once too; the driver ends only
    /// when every start ended.
    #[tokio::test]
    async fn claims_arriving_later_start_beside_running_ones() {
        let (tx, rx) = mpsc::unbounded_channel();
        let ended = Mutex::new(0);
        let claims = async {
            let tx = tx;
            for _ in 0..3 {
                tx.send(()).unwrap();
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let t0 = Instant::now();
        let launches = drive(rx, |()| async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            *ended.lock().unwrap() += 1;
        });
        tokio::join!(claims, launches);
        assert_eq!(*ended.lock().unwrap(), 3);
        assert!(t0.elapsed() < Duration::from_millis(800));
    }

    /// A failed start (here: one that ends at once with an error of its own) never stops the
    /// others: they still run to their end.
    #[tokio::test]
    async fn a_failed_start_does_not_stop_the_others() {
        let (tx, rx) = mpsc::unbounded_channel();
        let outcomes = Mutex::new(Vec::new());
        let claims = async {
            let tx = tx;
            for n in 0..4 {
                tx.send(n).unwrap();
            }
        };
        let launches = drive(rx, |n: u32| {
            let outcomes = &outcomes;
            async move {
                let result: Result<(), String> = if n == 1 {
                    Err("cannot start on hpbox: clone failed".into())
                } else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    Ok(())
                };
                outcomes.lock().unwrap().push((n, result.is_ok()));
            }
        });
        tokio::join!(claims, launches);
        let mut outcomes = outcomes.into_inner().unwrap();
        outcomes.sort_unstable();
        assert_eq!(outcomes, [(0, true), (1, false), (2, true), (3, true)]);
    }

    /// A mark counts the start on its machine until it is dropped, also when it is dropped
    /// because the claim or the start failed.
    #[test]
    fn a_start_counts_on_its_machine_while_it_runs() {
        let launches = Launches::default();
        let a = launches.mark("hpbox");
        let b = launches.mark("hpbox");
        let c = launches.mark("local");
        assert_eq!(launches.starting_on("hpbox"), 2);
        assert_eq!(launches.starting_on("local"), 1);
        assert_eq!(launches.starting_on("mini"), 0);
        drop(a);
        assert_eq!(launches.starting_on("hpbox"), 1);
        drop((b, c));
        assert_eq!(launches.starting_on("hpbox"), 0);
        assert_eq!(launches.starting_on("local"), 0);
    }

    /// #2105: a claimed start names its issue until it is done, so its lease is not released
    /// while the copy to the worker machine runs and the machine does not list the worker yet.
    #[test]
    fn a_claimed_start_holds_its_issue_until_done() {
        let launches = Launches::default();
        let mark = launches.mark("hpbox");
        assert!(!launches.starting_issue("o/r#1"));
        mark.claimed("o/r#1");
        assert!(launches.starting_issue("o/r#1"));
        assert!(!launches.starting_issue("o/r#2"));
        drop(mark);
        assert!(!launches.starting_issue("o/r#1"));
    }

    /// Only so many starts run on one machine at once; another machine has turns of its own.
    #[tokio::test]
    async fn starts_on_one_machine_take_turns() {
        let launches = Launches::default();
        let first = launches.permit_of("hpbox", 2).await;
        let _second = launches.permit_of("hpbox", 2).await;
        let third = launches.permit_of("hpbox", 2);
        tokio::pin!(third);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut third)
                .await
                .is_err(),
            "a third start ran on the machine at once"
        );
        let _elsewhere = tokio::time::timeout(Duration::from_millis(50), launches.permit("mini"))
            .await
            .expect("another machine waits for nothing");
        drop(first);
        tokio::time::timeout(Duration::from_millis(50), &mut third)
            .await
            .expect("the turn freed by the first start");
    }

    /// Two starts on the same copy take turns; other copies go on at once.
    #[tokio::test]
    async fn starts_on_one_copy_take_turns() {
        let launches = Launches::default();
        let same = remote_copy("hpbox", "o/app");
        let held = launches.copy_lock(&same).await;
        let waiting = launches.copy_lock(&same);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut waiting)
                .await
                .is_err(),
            "two starts used one copy at once"
        );
        for other in [
            remote_copy("hpbox", "o/lib"),
            remote_copy("mini", "o/app"),
            local_copy(std::path::Path::new("/w/o/app")),
        ] {
            let _guard =
                tokio::time::timeout(Duration::from_millis(50), launches.copy_lock(&other))
                    .await
                    .expect("another copy waits for nothing");
        }
        drop(held);
        tokio::time::timeout(Duration::from_millis(50), &mut waiting)
            .await
            .expect("the copy is free again");
    }
}
