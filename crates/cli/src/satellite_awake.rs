//! The satellite holds a sleep lock while a worker runs or this machine's desktop is in use.
//! The display may turn off. Closing the service releases the lock too.

use super::State;
use crate::pty_host::mono_ms;
use gitoodo_core::desktop_turn::{self, OWN};
use gitoodo_core::keep_awake::{self, Hold};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use time::OffsetDateTime;
use tokio::time::Instant;

/// Periodic reconciliation, also checking that a Linux inhibitor is still running.
const EVERY: Duration = Duration::from_secs(30);
/// Poll the lease when filesystem notifications cannot be set up.
const POLL: Duration = Duration::from_millis(250);
/// How long after a refused lock (no logind, a refusal) the next try waits.
const RETRY: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct Awake {
    // Count processes until their PTY reports exit. The issue can leave the workers map
    // earlier, for example while a closing worker still has time to read its reply.
    workers: AtomicUsize,
    changed: tokio::sync::Notify,
}

impl Awake {
    pub(super) fn worker_started(&self) {
        self.workers.fetch_add(1, Ordering::Relaxed);
        self.changed.notify_one();
    }

    pub(super) fn worker_exited(&self) {
        self.workers.fetch_sub(1, Ordering::Relaxed);
        self.changed.notify_one();
    }

    pub(super) fn wanted(&self, desktop_active: bool) -> bool {
        keep_awake::wanted(self.workers.load(Ordering::Relaxed), desktop_active)
    }
}

/// Turns can be taken or released by a separate local or SSH command. Watch the containing
/// directory because the lease is written by atomic replacement and removed on release.
fn watch_desktop(
    state_dir: &Path,
    changed: impl Fn() + Send + 'static,
) -> notify::Result<RecommendedWatcher> {
    let dir = state_dir.join(gitoodo_core::desktop_wait::DIR);
    std::fs::create_dir_all(&dir)?;
    let lease = desktop_turn::lease_path(state_dir, OWN);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if event.map_or(true, |event| {
            event.need_rescan()
                || (!event.kind.is_access()
                    && event
                        .paths
                        .iter()
                        .any(|path| path.file_name() == lease.file_name()))
        }) {
            changed();
        }
    })?;
    watcher.watch(&dir, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

/// The next expiry of this machine's lease. An expired lease can remain on disk.
fn desktop_remaining(state_dir: &Path, now: OffsetDateTime) -> Option<Duration> {
    let lease = desktop_turn::last_lease(state_dir, OWN)?;
    let until = OffsetDateTime::from_unix_timestamp(lease.until).ok()?;
    (until > now).then(|| (until - now).unsigned_abs())
}

/// Takes and releases the lock as jobs come and go, for as long as the service runs.
pub(super) async fn watch(state: Arc<State>) {
    let dir = gitoodo_core::paths::state_dir().ok();
    let desktop_watcher = dir.as_deref().map(|dir| {
        let state = Arc::clone(&state);
        watch_desktop(dir, move || state.awake.changed.notify_one())
    });
    let every = if let Some(Err(error)) = &desktop_watcher {
        tracing::warn!(event = "satellite.desktop_lease_watch_failed", %error, "polling the desktop lease");
        POLL
    } else {
        EVERY
    };
    let mut held: Option<Hold> = None;
    let mut refused: Option<(String, u64)> = None;
    loop {
        let checked = Instant::now();
        let desktop = dir
            .as_deref()
            .and_then(|dir| desktop_remaining(dir, OffsetDateTime::now_utc()));
        let wanted = state.awake.wanted(desktop.is_some());
        if let Some(hold) = held.as_mut()
            && (!wanted || !hold.holds())
        {
            held = None;
            tracing::info!(
                event = "satellite.keep_awake",
                held = false,
                "sleep lock released"
            );
        }
        let retry_due = refused
            .as_ref()
            .is_none_or(|(_, at)| mono_ms().saturating_sub(*at) >= millis(RETRY));
        if wanted && held.is_none() && retry_due {
            match tokio::task::spawn_blocking(Hold::acquire).await {
                Ok(Ok(hold)) => {
                    held = Some(hold);
                    refused = None;
                    tracing::info!(
                        event = "satellite.keep_awake",
                        held = true,
                        "sleep lock held while a job runs; the display may turn off"
                    );
                }
                Ok(Err(why)) => {
                    if refused.as_ref().is_none_or(|(last, _)| *last != why) {
                        tracing::warn!(
                            event = "satellite.keep_awake_refused",
                            error = %why,
                            "no sleep lock; this computer may sleep during a job"
                        );
                    }
                    refused = Some((why, mono_ms()));
                }
                Err(_) => refused = Some(("the lock task failed".to_owned(), mono_ms())),
            }
        }
        let next = desktop.map_or(every, |remaining| remaining.min(every));
        tokio::select! {
            () = tokio::time::sleep_until(checked + next) => {}
            () = state.awake.changed.notified() => {}
        }
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod satellite_awake_tests {
    use super::*;
    use futures_util::FutureExt as _;
    use gitoodo_core::desktop_turn::{HOLD_SECS, Turn};
    use gitoodo_core::dispatcher_rpc::{Reply, Request};
    use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};
    use tokio::io::BufReader;

    #[tokio::test]
    async fn local_desktop_grant_and_release_wake_the_watcher() {
        let state = tempfile::tempdir().unwrap();
        let dir = state.path();
        let changed = Arc::new(tokio::sync::Notify::new());
        let watch = |changed: Arc<tokio::sync::Notify>| {
            watch_desktop(dir, move || changed.notify_one()).unwrap()
        };
        let watcher = watch(Arc::clone(&changed));
        let now = OffsetDateTime::now_utc();

        assert_eq!(
            desktop_turn::take(
                dir,
                OWN,
                "worker",
                "check",
                now.unix_timestamp(),
                || None,
                0
            )
            .unwrap(),
            Turn::Granted
        );
        tokio::time::timeout(Duration::from_secs(5), changed.notified())
            .await
            .expect("grant should wake the watcher");
        assert!(Awake::default().wanted(desktop_remaining(dir, now).is_some()));

        drop(watcher);
        // Use a fresh registration so a second grant event can't satisfy the release check.
        let released = Arc::new(tokio::sync::Notify::new());
        let _watcher = watch(Arc::clone(&released));
        assert!(desktop_turn::release(dir, OWN, "worker").unwrap());
        tokio::time::timeout(Duration::from_secs(5), released.notified())
            .await
            .expect("release should wake the watcher");
        assert!(!Awake::default().wanted(desktop_remaining(dir, now).is_some()));
    }

    #[test]
    fn worker_changes_wake_the_watcher_until_the_last_process_exits() {
        let awake = Awake::default();
        let changes = [
            (Awake::worker_started as fn(&Awake), true),
            (Awake::worker_started, true),
            (Awake::worker_exited, true),
            (Awake::worker_exited, false),
        ];
        for (change, wanted) in changes {
            change(&awake);
            assert!(awake.changed.notified().now_or_never().is_some());
            assert_eq!(awake.wanted(false), wanted);
        }
    }

    #[test]
    fn only_a_current_lease_for_this_desktop_counts() {
        let state = tempfile::tempdir().unwrap();
        let dir = state.path();
        let now = OffsetDateTime::from_unix_timestamp(1_000).unwrap();
        let take = |target, at: OffsetDateTime| {
            assert_eq!(
                desktop_turn::take(
                    dir,
                    target,
                    "worker",
                    "check",
                    at.unix_timestamp(),
                    || None,
                    0
                )
                .unwrap(),
                Turn::Granted
            );
        };

        take("another-desktop", now);
        assert!(desktop_remaining(dir, now).is_none());
        take(OWN, now);
        let expiry = now + time::Duration::seconds(HOLD_SECS);
        assert_eq!(
            desktop_remaining(dir, expiry - time::Duration::milliseconds(1)),
            Some(Duration::from_millis(1))
        );
        assert!(desktop_remaining(dir, expiry).is_none());
    }

    #[tokio::test]
    async fn idle_main_host_requests_leave_the_sleep_lock_off() {
        let state = Arc::new(State::default());
        let wanted = || state.awake.wanted(false);
        let (ours, theirs) = tokio::io::duplex(8192);
        tokio::spawn(super::super::handle(theirs, Arc::clone(&state)));
        let (read, mut write) = tokio::io::split(ours);
        let mut read = BufReader::new(read);

        assert!(!wanted());
        write_message(&mut write, &Request::Report).await.unwrap();
        assert!(matches!(
            read_message::<Reply, _>(&mut read, MAX_REPLY)
                .await
                .unwrap(),
            Some(Reply::Report { .. })
        ));
        let after_report = wanted();

        let claim = Request::Claim {
            issues: Vec::new(),
            owner: None,
        };
        write_message(&mut write, &claim).await.unwrap();
        assert!(
            read_message::<Reply, _>(&mut read, MAX_REPLY)
                .await
                .unwrap()
                .is_some()
        );
        let after_claim = wanted();

        write_message(&mut write, &Request::Subscribe { rejoin: false })
            .await
            .unwrap();
        assert_eq!(
            read_message(&mut read, MAX_REPLY).await.unwrap(),
            Some(Reply::Ok)
        );
        assert!(super::super::lock(&state.subscriber).is_some());
        let after_subscribe = wanted();
        assert_eq!([after_report, after_claim, after_subscribe], [false; 3]);
    }
}
