//! Anonymous usage statistics (on by default, switchable off), app side: the managed tracker, the commands the window
//! uses, and the background loop that sends. Network only through `gitoodo_core::usage::client`.
//!
//! Hard stops: no site id at build time, UI automation (`GITOODO_UI_AUTOMATION=1`) and the test
//! access build. Under a hard stop the tracker lives in memory only and records nothing.
//! The loop never blocks the window: commands only touch the in-memory tracker; the state file is
//! written by the loop and at exit.

use crate::commands::AppState;
use gitoodo_core::store::{Language, Settings};
use gitoodo_core::usage::taxonomy::{Event, Forge, Milestone, service_cause};
use gitoodo_core::usage::tracker::{Batch, Tracker};
use gitoodo_core::usage::{Context, ENDPOINT, SITE_ID, Variant, client, context, payload};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Manager as _, Runtime, State};
use time::OffsetDateTime;
use tokio::sync::Notify;

/// First round after the start: the app has settled, a quick quit sends nothing.
const FIRST_ROUND: Duration = Duration::from_secs(60);
/// Later rounds.
const ROUND: Duration = Duration::from_secs(15 * 60);
/// Records read from each activity file per round.
const RECENT: usize = 500;

pub struct UsageState {
    tracker: Mutex<Tracker>,
    /// The language the window resolved "system" to.
    ui_language: Mutex<Option<Language>>,
    /// Wakes the loop early (after a yes).
    wake: Notify,
    /// Cancels a request on its way (after a no).
    cancel: Notify,
    variant: Variant,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this process must never record or send.
pub fn hard_stop() -> bool {
    crate::automation::enabled()
}

impl UsageState {
    pub fn load(dir: &std::path::Path) -> Self {
        Self::with_stop(dir, hard_stop())
    }

    fn with_stop(dir: &std::path::Path, stop: bool) -> Self {
        let tracker = if stop {
            Tracker::memory(false)
        } else {
            Tracker::open(dir, gitoodo_core::usage::allowed(SITE_ID, false))
        };
        Self {
            tracker: Mutex::new(tracker),
            ui_language: Mutex::new(None),
            wake: Notify::new(),
            cancel: Notify::new(),
            variant: Variant::current(cfg!(feature = "store")),
        }
    }

    /// Records `event` now; never blocks on I/O.
    pub fn track(&self, event: Event) {
        lock(&self.tracker).track(event, OffsetDateTime::now_utc());
    }

    /// Flushes the counts and writes the state file (at exit; no network).
    pub fn persist(&self) {
        let mut tracker = lock(&self.tracker);
        tracker.flush_counts();
        if let Err(err) = tracker.save() {
            tracing::warn!("usage statistics state not saved: {err}");
        }
    }
}

/// Records `event` if the usage state is managed (it always is after start-up).
pub fn track<R: Runtime>(app: &AppHandle<R>, event: Event) {
    if let Some(state) = app.try_state::<UsageState>() {
        state.track(event);
    }
}

/// The stored choice; `null` = not asked yet.
#[tauri::command]
pub fn usage_consent(state: State<'_, UsageState>) -> Option<bool> {
    lock(&state.tracker).consent()
}

/// Stores the choice. A no stops at once: queue and counts are deleted, a request on its way is
/// cancelled. A yes wakes the loop.
#[tauri::command]
pub fn set_usage_consent(state: State<'_, UsageState>, on: bool) {
    {
        let mut tracker = lock(&state.tracker);
        tracker.set_consent(on, OffsetDateTime::now_utc());
        if on {
            tracker.track(Event::Start, OffsetDateTime::now_utc());
        }
        if let Err(err) = tracker.save() {
            tracing::warn!("usage statistics state not saved: {err}");
        }
    }
    tracing::info!(on, "usage statistics choice stored");
    if on {
        state.wake.notify_one();
    } else {
        state.cancel.notify_waiters();
    }
}

/// One event from the window. Only the closed shapes of [`Event`] parse; anything else is refused
/// before it gets here.
#[tauri::command]
pub fn track_usage(state: State<'_, UsageState>, event: Event) {
    state.track(event);
}

/// The language the window shows ("system" resolved). Also kept in the settings while the
/// language setting is "System", so the services write on the forge in the app language
/// (`forge_language`, #980) without a window.
#[tauri::command]
pub fn usage_language(
    state: State<'_, UsageState>,
    settings: State<'_, AppState>,
    language: Language,
) {
    if language == Language::System {
        return;
    }
    *lock(&state.ui_language) = Some(language);
    if settings.snapshot().window_language == Some(language) {
        return;
    }
    let kept = settings.update(|current| {
        current.window_language = Some(language);
        Ok(())
    });
    if let Err(err) = kept {
        tracing::warn!("window language not kept: {err}");
    }
}

/// The window was closed while the first run was still open: which step it paused on.
pub fn onboarding_paused<R: Runtime>(app: &AppHandle<R>) {
    let Some(settings) = app.try_state::<AppState>().map(|s| s.snapshot()) else {
        return;
    };
    if let Some(progress) = settings.onboarding
        && !progress.done
        && let Some(step) = gitoodo_core::usage::taxonomy::step_at(progress.step)
    {
        track(app, Event::OnboardingPaused { step });
    }
}

/// Starts the loop (also when the statistics are off: it only acts after a yes).
pub fn spawn<R: Runtime>(app: &AppHandle<R>) {
    if hard_stop() || SITE_ID.is_none() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(state) = app.try_state::<UsageState>() else {
            return;
        };
        state.track(Event::Start);
        let mut wait = FIRST_ROUND;
        loop {
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = state.wake.notified() => {}
            }
            wait = ROUND;
            round(&app, &state).await;
        }
    });
}

/// Forge type per account, probing Gitea-API servers once for Forgejo.
async fn forges(state: &UsageState, settings: &Settings) -> Vec<(String, Forge)> {
    let known = lock(&state.tracker).flavors().clone();
    let mut out = Vec::new();
    for account in &settings.accounts {
        let flavor = known.get(&account.id).copied();
        let mut forge = context::forge_of(account.kind, &account.base_url, flavor);
        if flavor.is_none()
            && forge == Forge::Gitea
            && let Some(forgejo) = client::is_forgejo(&account.base_url).await
        {
            forge = if forgejo {
                Forge::Forgejo
            } else {
                Forge::Gitea
            };
            lock(&state.tracker).set_flavor(account.id.clone(), forge);
        }
        out.push((account.id.clone(), forge));
    }
    out
}

/// Worker starts, service errors and merges the services recorded since the last look.
fn harvest(tracker: &mut Tracker) {
    let Some(since) = tracker.watermark() else {
        return;
    };
    let Ok(dir) = gitoodo_core::paths::state_dir() else {
        return;
    };
    use gitoodo_core::activity::{self, Component};
    let mut newest = since;
    let ms = |at: OffsetDateTime| i64::try_from(at.unix_timestamp_nanos() / 1_000_000).unwrap_or(0);
    let now = OffsetDateTime::now_utc();
    for component in [Component::Dispatcher, Component::Classifier] {
        for record in activity::read_recent(&activity::path_in(&dir, component), RECENT) {
            let at = ms(record.at);
            if at <= since {
                continue;
            }
            newest = newest.max(at);
            let event = match record.event {
                activity::Event::WorkerStarted { .. } => Event::WorkerStarted,
                activity::Event::StartRefused { cause, .. }
                | activity::Event::Error { cause, .. } => Event::ServiceError {
                    category: service_cause(cause),
                },
                activity::Event::Started
                | activity::Event::Poll { .. }
                | activity::Event::Delivered { .. } => continue,
            };
            tracker.track(event, now);
        }
    }
    for write in gitoodo_core::forge_log::read_recent(&dir, RECENT) {
        let at = ms(write.at);
        if at <= since {
            continue;
        }
        newest = newest.max(at);
        if write.ok && write.action == "merge" {
            tracker.track(Event::PullMerged, now);
        }
    }
    tracker.set_watermark(newest);
}

/// One round: collect, then send what waits.
async fn round<R: Runtime>(app: &AppHandle<R>, state: &UsageState) {
    if lock(&state.tracker).install().is_none() {
        return;
    }
    let Some(settings) = app.try_state::<AppState>().map(|s| s.snapshot()) else {
        return;
    };
    let present = forges(state, &settings).await;
    let hub = app.try_state::<crate::sync::SyncHub>();
    let questions = hub.as_ref().is_some_and(|h| h.counts().questions > 0);
    let repos = hub.as_ref().map_or(0, |h| h.enabled_repo_count());
    let now = OffsetDateTime::now_utc();
    let today = now.to_offset(crate::reminder::local_offset()).date();
    let ctx = Context::from_settings(
        &settings,
        state.variant,
        *lock(&state.ui_language),
        u32::try_from(repos).unwrap_or(u32::MAX),
        lock(&state.tracker).flavors(),
    );
    {
        let mut tracker = lock(&state.tracker);
        tracker.accounts(&present, now);
        harvest(&mut tracker);
        if questions {
            tracker.milestone(Milestone::FirstQuestionSeen, now);
        }
        tracker.alive(today, now);
        tracker.flush_counts();
    }
    // A few batches per round at most; the rest waits for the next one.
    for _ in 0..5 {
        let Some(site) = SITE_ID else { return };
        let Some(batch) = lock(&state.tracker).batch(OffsetDateTime::now_utc()) else {
            break;
        };
        if !send(state, site, &ctx, &batch).await {
            break;
        }
    }
    if let Err(err) = lock(&state.tracker).save() {
        tracing::warn!("usage statistics state not saved: {err}");
    }
}

/// Sends one batch; a no while it is on its way cancels it. Returns whether it went through.
async fn send(state: &UsageState, site: u32, ctx: &Context, batch: &Batch) -> bool {
    let now = OffsetDateTime::now_utc();
    let requests: Vec<String> = batch
        .hits
        .iter()
        .map(|hit| {
            payload::request(
                site,
                hit,
                ctx,
                &batch.install,
                now,
                gitoodo_core::usage::tracker::rand(),
            )
        })
        .collect();
    let body = payload::bulk_body(&requests);
    let result = tokio::select! {
        result = client::send(ENDPOINT, body) => result,
        () = state.cancel.notified() => return false,
    };
    match result {
        Ok(()) => {
            let mut tracker = lock(&state.tracker);
            if tracker.current(batch) {
                tracker.confirm(batch);
            }
            true
        }
        Err(err) => {
            tracing::debug!("usage statistics not sent: {err}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_builds_track_like_direct_ones_under_their_own_variant() {
        let id = Variant::current(cfg!(feature = "store")).id();
        if cfg!(all(feature = "store", target_os = "macos")) {
            assert_eq!(id, "mas");
        } else if cfg!(all(feature = "store", windows)) {
            assert_eq!(id, "msix");
        } else if cfg!(target_os = "macos") {
            assert_eq!(id, "direct-mac");
        } else if cfg!(windows) {
            assert_eq!(id, "win-installer");
        }
        // The store feature adds no stop of its own.
        let dir = tempfile::tempdir().unwrap();
        let state = UsageState::with_stop(dir.path(), false);
        assert_eq!(lock(&state.tracker).enabled(), SITE_ID.is_some());
    }

    #[test]
    fn a_hard_stop_records_and_writes_nothing() {
        if cfg!(feature = "test-access") {
            assert!(
                hard_stop(),
                "the test access build is always in automation mode"
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let state = UsageState::with_stop(dir.path(), true);
        set_consent_on(&state);
        state.track(Event::Start);
        state.persist();
        let t = lock(&state.tracker);
        assert!(t.queued().is_empty());
        assert!(t.install().is_none());
        assert!(!dir.path().join(gitoodo_core::usage::tracker::FILE).exists());
    }

    fn set_consent_on(state: &UsageState) {
        lock(&state.tracker).set_consent(true, OffsetDateTime::now_utc());
    }
}
