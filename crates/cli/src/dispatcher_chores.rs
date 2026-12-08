//! The main loop's long chores (#2105): the cleanup round (`sweep_due`) and the disk round
//! (`disk_tick`) take minutes on a machine with many repositories. Run as one arm of the main
//! loop, a worker's end waited until they were done (resolver shown as running for 3 minutes).
//!
//! A chore now runs next to the main loop's other arms: at every `await` of the chore (a forge
//! call, a git process, a satellite request) the loop handles exits, push rounds and the remote
//! poll. The chores of one lane never run at the same time as each other; a tick that comes
//! while one runs is kept and runs after it.
//!
//! #2105: the main loop has two such lanes. The cleanup lane runs the cleanup and disk rounds
//! and the app's leftover decisions and Storage requests (`hygiene_requests`, which may read the
//! disks or reconcile, so it was a minute-long step of each push round). The merge lane runs the
//! merge round (merge tries, branch updates, the pull requests a human merges: many forge calls,
//! tens of seconds with many pull requests). An issue a merge round works on stays active work
//! for the push rounds and cleanups next to it (`checking`, `polling`). The starts of a push
//! round run next to the loop as well (`dispatcher_launch.rs`).
//!
//! The push lane runs the push rounds (requeue, dispatch, recovery): each claim of a round is a
//! classifier call that writes the lease to the forge, seconds each on a slow forge, so a round
//! took 10 to 40 s and a worker's end waited for it. A tick while a round runs is dropped, the
//! next tick after it starts the next round.
//!
//! #2317: the remaining steps that awaited in an arm of the main loop run in lanes of their own
//! as well, one lane per kind: the remote poll (satellite runs, a request per worker machine),
//! the nested-agent check, the usage round (the agents' usage queries, login offers), the
//! automations and the handling of a worker's end (`on_event`: its push, its pull request, its
//! labels). An arm only starts such a lane when it is free (its tick, or the next event, waits
//! for it), so at most one of each kind runs, and the loop goes on handling ticks, claims,
//! starts and the other lanes while one runs. A worker whose end is being handled stays active
//! work for the cleanup and the push rounds next to it (`Dispatcher::handling`).
//!
//! Each lane's chore, and each start, runs as a task of its own on the runtime's threads
//! ([`beside`]), not inside the loop's task: a step that works without an `await` (a git
//! process waited for, a folder walk, a lease file read) held the whole loop there, a push round
//! up to 17 s at a time, and a stop or a worker's end waited for it. In its own task such a step
//! holds only its lane (`dispatch.lane_blocked` names it). The cleanup checks whether an issue
//! is in use and removes its worktree under the removal turn (`Dispatcher::removals`), which a
//! start passes once its issue counts as in use and before it touches the worktree, so no start
//! on another thread gets between the check and the removal.
//!
//! The lanes log their own slowness as `dispatch.lane_slow` (they run beside the loop and hold
//! nothing up), with the parts of the time (#2317): the forge's requests and their time, the
//! classifier's requests and their time, and the rest (git, files, waits for a turn);
//! `dispatch.loop_slow` is only what held the loop itself.

use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

/// A main-loop arm slower than this is logged (`dispatch.loop_slow`), and so is a lane's run
/// (`dispatch.lane_slow`).
pub(super) const SLOW_ARM: Duration = Duration::from_secs(10);

/// Which chore is due or running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Chore {
    Sweep,
    Disk,
    Requests,
    Merge,
    Push,
    Remote,
    Nested,
    Usage,
    Automations,
    Event,
}

impl Chore {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Sweep => "sweep",
            Self::Disk => "disk",
            Self::Requests => "requests",
            Self::Merge => "merge",
            Self::Push => "push",
            Self::Remote => "remote",
            Self::Nested => "nested",
            Self::Usage => "usage",
            Self::Automations => "automations",
            Self::Event => "event",
        }
    }

    /// The chore logs its own slowness, with its steps ([`Steps::note_slow`]).
    pub(super) const fn timed_itself(self) -> bool {
        matches!(
            self,
            Self::Push | Self::Sweep | Self::Remote | Self::Event | Self::Disk | Self::Merge
        )
    }
}

pub(super) type Running<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

/// The chore that runs and the ticks that wait for it.
#[derive(Default)]
pub(super) struct Chores<'a> {
    running: Option<(Chore, Instant, Running<'a>)>,
    due: Vec<Chore>,
}

impl<'a> Chores<'a> {
    /// Notes `chore` as due (once, however many ticks come while another runs).
    pub(super) fn due(&mut self, chore: Chore) {
        if !self.due.contains(&chore) && self.running.as_ref().is_none_or(|(c, ..)| *c != chore) {
            self.due.push(chore);
        }
    }

    /// A chore runs.
    pub(super) const fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// The next due chore, when none runs (taken off the due list).
    pub(super) fn next(&mut self) -> Option<Chore> {
        if self.running.is_some() || self.due.is_empty() {
            return None;
        }
        Some(self.due.remove(0))
    }

    /// Starts the next due chore with the work `make` gives for it, when none runs.
    pub(super) fn start_next(&mut self, make: impl FnOnce(Chore) -> Running<'a>) {
        if let Some(chore) = self.next() {
            self.running = Some((chore, Instant::now(), make(chore)));
        }
    }

    /// Starts `chore` with `work` at once; only while none runs (the caller's arm waits for
    /// that: `if !lane.busy()`), else the work is dropped unstarted.
    pub(super) fn start(&mut self, chore: Chore, work: Running<'a>) {
        debug_assert!(
            self.running.is_none(),
            "{} started beside a running chore",
            chore.name()
        );
        if self.running.is_none() {
            self.running = Some((chore, Instant::now(), work));
        }
    }

    /// Starts `chore` with `work` at once as a task of its own ([`beside`], named after the
    /// chore); only while none runs, as [`Chores::start`].
    pub(super) fn spawn<F>(
        &mut self,
        chore: Chore,
        beat: Option<&'static gitoodo_core::watchdog::Heartbeat>,
        work: F,
    ) where
        F: Future<Output = ()> + Send + 'static,
    {
        let log_slow = !chore.timed_itself();
        self.start(chore, Box::pin(beside(chore.name(), log_slow, beat, work)));
    }

    /// Ends when the running chore is done (never while none runs); the main loop then calls
    /// [`Chores::finished`].
    pub(super) async fn drive(&mut self, beat: Option<&gitoodo_core::watchdog::Heartbeat>) {
        match self.running.as_mut() {
            Some((chore, _, work)) => polled(chore.name(), beat, work.as_mut()).await,
            None => std::future::pending().await,
        }
    }

    /// Clears the chore [`Chores::drive`] finished (its task logged it when it took long).
    pub(super) fn finished(&mut self) {
        self.running = None;
    }

    /// The running chore to its end (the service stops: no forge write is cut off halfway).
    pub(super) async fn finish(mut self) {
        if let Some((_, _, work)) = self.running.take() {
            work.await;
        }
    }
}

/// The main loop's lanes, one per kind of chore (the cleanup lane runs its four kinds one after
/// the other).
#[derive(Default)]
pub(super) struct Lanes<'a> {
    pub(super) cleanup: Chores<'a>,
    pub(super) merge: Chores<'a>,
    pub(super) push: Chores<'a>,
    pub(super) remote: Chores<'a>,
    pub(super) nested: Chores<'a>,
    pub(super) usage: Chores<'a>,
    pub(super) automations: Chores<'a>,
    pub(super) event: Chores<'a>,
}

impl Lanes<'_> {
    /// Drives every lane; ends when one finished its chore (cleared, logged when slow) and
    /// says which, as the main loop's arm name.
    pub(super) async fn drive(
        &mut self,
        beat: Option<&gitoodo_core::watchdog::Heartbeat>,
    ) -> &'static str {
        let (lane, name) = tokio::select! {
            () = self.cleanup.drive(beat) => (&mut self.cleanup, "chore"),
            () = self.merge.drive(beat) => (&mut self.merge, "merge_done"),
            () = self.push.drive(beat) => (&mut self.push, "push_done"),
            () = self.remote.drive(beat) => (&mut self.remote, "remote_done"),
            () = self.nested.drive(beat) => (&mut self.nested, "nested_done"),
            () = self.usage.drive(beat) => (&mut self.usage, "usage_done"),
            () = self.automations.drive(beat) => (&mut self.automations, "automations_done"),
            () = self.event.drive(beat) => (&mut self.event, "event_done"),
        };
        lane.finished();
        name
    }

    /// Every running chore to its end (the service stops).
    pub(super) async fn finish(self) {
        tokio::join!(
            self.cleanup.finish(),
            self.merge.finish(),
            self.push.finish(),
            self.remote.finish(),
            self.nested.finish(),
            self.usage.finish(),
            self.automations.finish(),
            self.event.finish(),
        );
    }
}

/// A single step of a chore or start longer than this held the whole main loop: it runs in the
/// loop's task, so work without an `await` (a git process waited for, a folder walk) belongs on
/// a blocking thread. Logged as `dispatch.loop_blocked` to find such a step.
pub(super) const BLOCKING_STEP: Duration = Duration::from_secs(1);

/// Drives `work` and logs each of its steps (one poll) that took [`BLOCKING_STEP`] or more.
/// While a step runs, `beat` names it, so the watchdog names it should the step never end.
pub(super) async fn polled<F: Future + ?Sized>(
    what: &'static str,
    beat: Option<&gitoodo_core::watchdog::Heartbeat>,
    work: Pin<&mut F>,
) -> F::Output {
    polled_as(Held::Loop, what, beat, work).await
}

/// What a step without an `await` held up.
#[derive(Clone, Copy)]
enum Held {
    /// The main loop's task (`dispatch.loop_blocked`).
    Loop,
    /// One lane's own task ([`beside`], `dispatch.lane_blocked`): a thread of the runtime.
    Lane,
}

/// Runs `work` as a task of its own on the runtime's threads (#2317); the returned future ends
/// when it is done, and the lane waits for that (cheap to poll from the loop). A panic of the
/// work goes on in the caller, as it did when the loop drove the work itself. Each step without
/// an `await` of [`BLOCKING_STEP`] or more is logged as `dispatch.lane_blocked`, and, with
/// `log_slow`, a run of [`SLOW_ARM`] or more as `dispatch.lane_slow` with the parts of its time
/// (a chore with steps logs that itself, [`Steps::note_slow`]).
pub(super) fn beside<F>(
    what: &'static str,
    log_slow: bool,
    beat: Option<&'static gitoodo_core::watchdog::Heartbeat>,
    work: F,
) -> impl Future<Output = ()> + Send + 'static
where
    F: Future<Output = ()> + Send + 'static,
{
    // Keep the dispatch round off the runtime thread stack as the measurement wrappers move it.
    let mut work = Box::pin(work);
    let task = tokio::spawn(async move {
        let started = Instant::now();
        let run = async move {
            polled_as(Held::Lane, what, beat, work.as_mut()).await;
            if log_slow {
                lane_slow(what, started.elapsed(), "", "");
            }
        };
        measured(run).await;
    });
    async move {
        if let Err(err) = task.await
            && err.is_panic()
        {
            std::panic::resume_unwind(err.into_panic());
        }
    }
}

async fn polled_as<F: Future + ?Sized>(
    held: Held,
    what: &'static str,
    beat: Option<&gitoodo_core::watchdog::Heartbeat>,
    mut work: Pin<&mut F>,
) -> F::Output {
    // A synchronous step in a lane may occupy the runtime's last worker thread.
    // Let Tokio hand its other tasks to another thread while that poll runs.
    let may_block = matches!(held, Held::Lane)
        && matches!(
            tokio::runtime::Handle::current().runtime_flavor(),
            tokio::runtime::RuntimeFlavor::MultiThread
        );
    std::future::poll_fn(|cx| {
        let started = Instant::now();
        if let Some(beat) = beat {
            beat.doing(what);
        }
        let step = if may_block {
            tokio::task::block_in_place(|| work.as_mut().poll(cx))
        } else {
            work.as_mut().poll(cx)
        };
        if let Some(beat) = beat {
            beat.doing("");
        }
        let took = started.elapsed();
        if took >= BLOCKING_STEP {
            match held {
                Held::Loop => tracing::warn!(
                    event = "dispatch.loop_blocked",
                    what,
                    ms = millis(took),
                    "a step next to the main loop held it up"
                ),
                Held::Lane => tracing::warn!(
                    event = "dispatch.lane_blocked",
                    what,
                    ms = millis(took),
                    "a step without an await held its lane's thread"
                ),
            }
        }
        step
    })
    .await
}

/// Measure one loop iteration or background job independently of concurrent work.
pub(super) async fn measured<F: Future>(work: F) -> F::Output {
    let counted = gitoodo_core::forge::stats::counted(gitoodo_core::service_rpc::counted(work));
    let ((result, _), _) = LOCAL_IO.scope(Default::default(), counted).await;
    result
}

/// Logs a main-loop arm that held the loop for [`SLOW_ARM`] or more.
pub(super) fn note_slow(arm: &'static str, started: Instant) {
    let took = started.elapsed();
    if took >= SLOW_ARM {
        let parts = Parts::of(took);
        tracing::warn!(
            event = "dispatch.loop_slow",
            forge_ms = parts.forge_ms,
            forge_wait_ms = parts.forge_wait_ms,
            rpc_ms = parts.rpc_ms,
            git_ms = parts.git_ms,
            fs_ms = parts.fs_ms,
            rest_ms = parts.rest_ms,
            arm,
            ms = millis(took),
            "a main loop step took long"
        );
    }
}

tokio::task_local! {
    static LOCAL_IO: std::cell::Cell<(u64, u64)>;
}

/// Time spent waiting for a blocking git operation or filesystem job, including scheduling.
#[derive(Clone, Copy)]
pub(super) enum LocalIo {
    Git,
    Filesystem,
}

impl LocalIo {
    pub(super) async fn blocking<F, T>(self, job: F) -> Result<T, tokio::task::JoinError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let started = Instant::now();
        let result = tokio::task::spawn_blocking(job).await;
        let _ = LOCAL_IO.try_with(|time| {
            let (git, fs) = time.get();
            let ms = millis(started.elapsed());
            time.set(match self {
                Self::Git => (git.saturating_add(ms), fs),
                Self::Filesystem => (git, fs.saturating_add(ms)),
            });
        });
        result
    }
}

/// Where the time of a lane's run went so far (#2317), in the task [`beside`] runs it in: the
/// forge's requests and their time added up (with the waits before a repeat), the classifier's
/// requests and their time, and the rest (git, files, waits for a turn). Requests that ran at
/// the same time add up to more than the run took; the rest is then 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Parts {
    pub(super) forge_requests: u64,
    pub(super) forge_ms: u64,
    pub(super) forge_wait_ms: u64,
    pub(super) rpc_calls: u64,
    pub(super) rpc_ms: u64,
    pub(super) git_ms: u64,
    pub(super) fs_ms: u64,
    pub(super) rest_ms: u64,
}

impl Parts {
    /// The parts of `took` so far; all 0 but the rest outside a lane's task.
    pub(super) fn of(took: Duration) -> Self {
        let (git_ms, fs_ms) = LOCAL_IO.try_with(std::cell::Cell::get).unwrap_or_default();
        let forge = gitoodo_core::forge::stats::so_far().unwrap_or_default();
        let rpc = gitoodo_core::service_rpc::calls_so_far().unwrap_or_default();
        Self {
            forge_requests: forge.requests,
            forge_ms: forge.ms,
            forge_wait_ms: forge.wait_ms,
            rpc_calls: rpc.calls,
            rpc_ms: rpc.ms,
            git_ms,
            fs_ms,
            rest_ms: millis(took)
                .saturating_sub(git_ms)
                .saturating_sub(fs_ms)
                .saturating_sub(forge.ms)
                .saturating_sub(forge.wait_ms)
                .saturating_sub(rpc.ms),
        }
    }
}

/// Logs a lane's run (beside the loop) that took [`SLOW_ARM`] or more, with the parts of its
/// time, its steps and the issue it was about (each may be empty).
pub(super) fn lane_slow(lane: &'static str, took: Duration, steps: &str, issue: &str) {
    if took < SLOW_ARM {
        return;
    }
    let parts = Parts::of(took);
    tracing::warn!(
        event = "dispatch.lane_slow",
        lane,
        ms = millis(took),
        steps,
        issue,
        forge_requests = parts.forge_requests,
        forge_ms = parts.forge_ms,
        forge_wait_ms = parts.forge_wait_ms,
        rpc_calls = parts.rpc_calls,
        rpc_ms = parts.rpc_ms,
        git_ms = parts.git_ms,
        fs_ms = parts.fs_ms,
        rest_ms = parts.rest_ms,
        "a lane beside the main loop took long"
    );
}

fn millis(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

/// The steps of one lane's run and how long each took, to name the slow one when the run is
/// slow (`dispatch.lane_slow` with `steps`).
pub(super) struct Steps {
    started: Instant,
    last: Instant,
    took: Vec<(&'static str, u128)>,
}

impl Default for Steps {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last: now,
            took: Vec::new(),
        }
    }
}

impl Steps {
    /// Notes the step that just ended.
    pub(super) fn done(&mut self, step: &'static str) {
        let now = Instant::now();
        self.took
            .push((step, now.duration_since(self.last).as_millis()));
        self.last = now;
    }

    /// The steps as `name=ms` pairs.
    pub(super) fn summary(&self) -> String {
        self.took
            .iter()
            .map(|(step, ms)| format!("{step}={ms}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Logs the steps, with the parts of their time, when all of them together took
    /// [`SLOW_ARM`] or more.
    pub(super) fn note_slow(&self, lane: &'static str) {
        let took = self.started.elapsed();
        if took >= SLOW_ARM {
            lane_slow(lane, took, &self.summary(), "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Chore, Chores};
    use std::time::Duration;

    /// #2105: a cleanup round that takes long no longer holds back a worker's end. The loop
    /// below is the main loop's shape: the chore is driven as one arm, worker exits come through
    /// another. With the chore run as an arm's body (the old loop), the exit waited for it.
    #[tokio::test]
    async fn a_long_cleanup_round_does_not_hold_back_worker_exits() {
        let (exits, mut exit_rx) = tokio::sync::mpsc::unbounded_channel::<&str>();
        let mut chores = Chores::default();
        chores.due(Chore::Sweep);
        chores.start_next(|_| Box::pin(tokio::time::sleep(Duration::from_secs(3))));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            exits.send("remote").unwrap();
            exits.send("local").unwrap();
        });
        let started = tokio::time::Instant::now();
        let mut handled = Vec::new();
        let mut cleanup_done = None;
        while cleanup_done.is_none() {
            tokio::select! {
                () = chores.drive(None) => {
                    chores.finished();
                    cleanup_done = Some(started.elapsed());
                }
                Some(exit) = exit_rx.recv() => handled.push((exit, started.elapsed())),
            }
        }
        assert_eq!(
            handled.iter().map(|(e, _)| *e).collect::<Vec<_>>(),
            ["remote", "local"]
        );
        for (exit, at) in &handled {
            assert!(*at < Duration::from_secs(1), "{exit} handled after {at:?}");
        }
        assert!(cleanup_done.unwrap() >= Duration::from_secs(3));
    }

    /// #2317 (acceptance): while a cleanup round runs for 5 minutes and a remote poll for a
    /// minute, a push round starts a ready worker and a worker's end (a stop from the overview)
    /// is handled within 5 s. The loop below has the main loop's shape: every step that waits
    /// runs in a lane, an arm only starts it. With the remote poll or the event awaited in an
    /// arm's body (the loop before), the event waited a minute for the poll.
    #[tokio::test]
    async fn a_slow_cleanup_and_remote_poll_hold_back_no_start_and_no_stop() {
        use std::cell::RefCell;
        let (events, mut event_rx) = tokio::sync::mpsc::unbounded_channel::<&str>();
        let handled = RefCell::new(Vec::new());
        let started = tokio::time::Instant::now();
        let note = |what: &'static str| handled.borrow_mut().push((what, started.elapsed()));
        let mut lanes = super::Lanes::default();
        lanes.cleanup.due(Chore::Sweep);
        lanes
            .cleanup
            .start_next(|_| Box::pin(tokio::time::sleep(Duration::from_secs(300))));
        let mut remote = tokio::time::interval(Duration::from_millis(50));
        let mut push = tokio::time::interval(Duration::from_millis(100));
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            events.send("stopped").unwrap();
        });
        let deadline = tokio::time::sleep(Duration::from_secs(5));
        tokio::pin!(deadline);
        while handled.borrow().len() < 2 {
            lanes.push.start_next(|_| {
                Box::pin(async {
                    // A push round's claim takes a moment (the lease comment), then the start.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    note("worker_started");
                })
            });
            tokio::select! {
                () = &mut deadline => panic!("worker start or stop exceeded five seconds"),
                arm = lanes.drive(None) => assert_ne!(arm, "chore", "the cleanup takes 5 minutes"),
                _ = remote.tick(), if !lanes.remote.busy() => {
                    lanes.remote.start(
                        Chore::Remote,
                        Box::pin(tokio::time::sleep(Duration::from_secs(60))),
                    );
                }
                _ = push.tick(), if handled.borrow().is_empty() => lanes.push.due(Chore::Push),
                Some(event) = event_rx.recv(), if !lanes.event.busy() => {
                    let note = &note;
                    lanes.event.start(Chore::Event, Box::pin(async move {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        note(if event == "stopped" { "stop_handled" } else { "other" });
                    }));
                }
            }
        }
        let handled = handled.borrow().clone();
        let mut names: Vec<_> = handled.iter().map(|(what, _)| *what).collect();
        names.sort_unstable();
        assert_eq!(names, ["stop_handled", "worker_started"]);
        for (what, at) in &handled {
            assert!(*at < Duration::from_secs(5), "{what} after {at:?}");
        }
        assert!(
            lanes.cleanup.busy() && lanes.remote.busy(),
            "both still run"
        );
    }

    /// #2317 (acceptance, the 17 s case): a step of a lane without an `await` (a git process
    /// waited for, a folder walk) blocks the thread it runs on. With the lanes polled in the
    /// loop's task it held the whole loop, and a stop waited for it; each lane in a task of its
    /// own ([`super::beside`]) holds only its own thread. Here the cleanup blocks its thread for
    /// 3 s and then runs for 5 minutes, the push round blocks for a second before its start, and
    /// a stop from the overview arrives meanwhile: it is handled at once, the start within 5 s.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lane_step_without_await_holds_back_no_stop_and_no_start() {
        use std::sync::{Arc, Mutex};
        let started = std::time::Instant::now();
        let handled = Arc::new(Mutex::new(Vec::new()));
        let note = {
            let handled = Arc::clone(&handled);
            move |what: &'static str| handled.lock().unwrap().push((what, started.elapsed()))
        };
        let mut lanes = super::Lanes::default();
        lanes.cleanup.due(Chore::Sweep);
        lanes.cleanup.start_next(|_| {
            Box::pin(super::beside("sweep", true, None, async {
                std::thread::sleep(Duration::from_secs(3));
                tokio::time::sleep(Duration::from_secs(300)).await;
            }))
        });
        lanes.push.due(Chore::Push);
        let push_note = note.clone();
        lanes.push.start_next(move |_| {
            Box::pin(super::beside("push", false, None, async move {
                std::thread::sleep(Duration::from_secs(1));
                push_note("worker_started");
            }))
        });
        let (events, mut event_rx) = tokio::sync::mpsc::unbounded_channel::<&str>();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            events.send("stopped").unwrap();
        });
        let deadline = tokio::time::sleep(Duration::from_secs(5));
        tokio::pin!(deadline);
        while handled.lock().unwrap().len() < 2 {
            tokio::select! {
                () = &mut deadline => panic!("worker start or stop exceeded five seconds"),
                arm = lanes.drive(None) => assert_ne!(arm, "chore", "the cleanup takes 5 minutes"),
                Some(event) = event_rx.recv(), if !lanes.event.busy() => {
                    let note = note.clone();
                    lanes.event.start(Chore::Event, Box::pin(super::beside("event", false, None, async move {
                        note(if event == "stopped" { "stop_handled" } else { "other" });
                    })));
                }
            }
        }
        let handled = handled.lock().unwrap().clone();
        let at = |what| handled.iter().find(|(w, _)| *w == what).map(|(_, at)| *at);
        let stop = at("stop_handled").expect("the stop is handled");
        assert!(
            stop < Duration::from_secs(1),
            "the stop waited {stop:?} for a step of another lane"
        );
        let start = at("worker_started").expect("the worker starts");
        assert!(start < Duration::from_secs(5), "the start after {start:?}");
        assert!(lanes.cleanup.busy(), "the cleanup still runs");
    }

    /// #2317: a lane's task counts its forge and classifier requests, so a slow run names where
    /// its time went; the rest (git, files) is what they leave.
    #[tokio::test]
    async fn a_lane_counts_the_parts_of_its_time() {
        use gitoodo_core::forge::stats::{self, Outcome};
        super::measured(async {
            stats::record(4_000, Outcome::Ok);
            stats::record(2_000, Outcome::Failed);
            stats::record_wait(1_000);
            let job = || std::thread::sleep(Duration::from_millis(10));
            super::LocalIo::Git.blocking(job).await.unwrap();
            super::LocalIo::Filesystem.blocking(job).await.unwrap();
            let dir = tempfile::tempdir().unwrap();
            let _ = gitoodo_core::service_rpc::request_at(
                &dir.path().join("missing"),
                &gitoodo_core::service_rpc::Request::Ping,
            )
            .await;
            let parts = super::Parts::of(Duration::from_secs(12));
            assert_eq!(
                (parts.forge_requests, parts.forge_ms, parts.forge_wait_ms),
                (2, 6000, 1000)
            );
            assert_eq!(parts.rpc_calls, 1);
            assert!(parts.git_ms >= 10 && parts.fs_ms >= 10);
            assert_eq!(
                parts.rest_ms,
                5000_u64.saturating_sub(parts.git_ms + parts.fs_ms + parts.rpc_ms)
            );
        })
        .await;
        assert_eq!(
            super::Parts::of(Duration::from_secs(3)).rest_ms,
            3_000,
            "outside a lane all of it is the rest"
        );
    }

    /// `polled` hands the work's steps and result through unchanged, also for a step that holds
    /// the thread (it is only logged).
    #[tokio::test]
    async fn polled_passes_steps_and_result_through() {
        let work = async {
            tokio::task::yield_now().await;
            std::thread::sleep(super::BLOCKING_STEP + Duration::from_millis(50));
            tokio::time::sleep(Duration::from_millis(10)).await;
            7
        };
        assert_eq!(super::polled("test", None, std::pin::pin!(work)).await, 7);
    }

    #[test]
    fn steps_name_each_step_with_its_time() {
        let mut steps = super::Steps::default();
        steps.done("a");
        std::thread::sleep(Duration::from_millis(20));
        steps.done("b");
        let summary = steps.summary();
        let parts: Vec<_> = summary.split(' ').collect();
        assert_eq!(parts.len(), 2);
        assert!(parts[0].starts_with("a="));
        let b: u128 = parts[1].strip_prefix("b=").unwrap().parse().unwrap();
        assert!(b >= 20, "{summary}");
    }

    /// #2105: push rounds run in their own lane. A tick while a round runs starts no second
    /// round beside it and is not kept; the next tick after the round starts the next one.
    #[test]
    fn a_push_tick_while_a_round_runs_is_dropped() {
        let mut pushing = Chores::default();
        pushing.due(Chore::Push);
        let mut rounds = 0;
        pushing.start_next(|_| {
            rounds += 1;
            Box::pin(async {})
        });
        pushing.due(Chore::Push);
        pushing.due(Chore::Push);
        pushing.start_next(|_| unreachable!("a second round beside the first"));
        pushing.finished();
        assert!(!pushing.busy());
        pushing.start_next(|_| unreachable!("a tick during the round was kept"));
        pushing.due(Chore::Push);
        pushing.start_next(|_| {
            rounds += 1;
            Box::pin(async {})
        });
        assert_eq!(rounds, 2);
    }

    #[test]
    fn chores_never_overlap_and_a_tick_while_running_is_kept_once() {
        let mut chores = Chores::default();
        chores.due(Chore::Sweep);
        chores.due(Chore::Disk);
        let mut started = None;
        chores.start_next(|chore| {
            started = Some(chore);
            Box::pin(async {})
        });
        assert_eq!(started, Some(Chore::Sweep));
        // While the sweep runs: no second chore, and its own tick is not queued twice.
        chores.due(Chore::Sweep);
        chores.due(Chore::Disk);
        assert!(chores.busy());
        assert_eq!(chores.next(), None);
        chores.finished();
        assert!(!chores.busy());
        assert_eq!(chores.next(), Some(Chore::Disk));
        assert_eq!(chores.next(), None);
    }
}
