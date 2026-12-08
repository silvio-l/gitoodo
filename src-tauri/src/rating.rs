//! Native rating request in store builds (#76, #712). The rules are in `gitoodo_core::rating`
//! and the shared cap with the support card in `gitoodo_core::asks`; this module keeps the
//! counters, feeds them from the answer and sync paths, and starts the system dialog (macOS
//! `SKStoreReviewController`, Windows `StoreContext`). In direct builds nothing is counted and
//! nothing is ever requested.
//!
//! It also builds the "rate in the store" link of the About section from the build-time store
//! IDs (`GITOODO_APPSTORE_ID`, `GITOODO_MSSTORE_PRODUCT_ID`); a click there is no ask.

use crate::asks::{AskCapStore, now_secs};
use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::asks::AskKind;
use gitoodo_core::rating::{Moment, RatingState};
use gitoodo_core::store::{StoreError, load_rating, save_rating};
use gitoodo_core::store_install::{ReviewStore, review_url};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;
use tauri::{AppHandle, Manager as _, Runtime};
use tauri_plugin_opener::OpenerExt as _;

/// Only the two store builds may ask; everything else is a no-op.
const AVAILABLE: bool = cfg!(all(feature = "store", any(target_os = "macos", windows)));

/// App Store ID (digits) of the macOS store build, set at build time; none in the repo.
const APPSTORE_ID: Option<&str> = option_env!("GITOODO_APPSTORE_ID");
/// Microsoft Store product ID (12 characters) of the MSIX build, set at build time.
const MSSTORE_PRODUCT_ID: Option<&str> = option_env!("GITOODO_MSSTORE_PRODUCT_ID");

/// Managed state: the counters, where they live, and the facts of the calm moment.
pub struct RatingStore {
    dir: PathBuf,
    state: Mutex<RatingState>,
    answers_in_flight: AtomicUsize,
    /// Reported by the frontend; busy until it says otherwise (fail closed).
    ui_calm: AtomicBool,
    started: Instant,
}

impl RatingStore {
    /// # Errors
    /// Unreadable counter file from a newer app version.
    pub fn load(dir: PathBuf) -> Result<Self, StoreError> {
        Ok(Self {
            state: Mutex::new(load_rating(&dir)?),
            dir,
            answers_in_flight: AtomicUsize::new(0),
            ui_calm: AtomicBool::new(false),
            started: Instant::now(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, RatingState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<T>(&self, change: impl FnOnce(&mut RatingState) -> T) -> Option<T> {
        if !AVAILABLE {
            return None;
        }
        let mut state = self.lock();
        let out = change(&mut state);
        self.save(&state);
        Some(out)
    }

    fn save(&self, state: &RatingState) {
        if let Err(err) = save_rating(&self.dir, state) {
            tracing::warn!(event = "rating_save_failed", component = "rating", error = %err);
        }
    }
}

/// Whether the running install really came from the store; checked once per run.
fn store_install() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(detect_store_install)
}

#[cfg(target_os = "macos")]
fn detect_store_install() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        gitoodo_core::store_install::macos_store_install(
            &exe,
            gitoodo_scoped_folder::install::file_exists,
        )
    })
}

#[cfg(windows)]
fn detect_store_install() -> bool {
    gitoodo_core::store_install::windows_store_install(
        gitoodo_scoped_folder::install::package_full_name().as_deref(),
    )
}

#[cfg(not(any(target_os = "macos", windows)))]
const fn detect_store_install() -> bool {
    false
}

/// Marks an answer as in flight until dropped; no request is made meanwhile.
pub struct AnswerGuard<R: Runtime>(AppHandle<R>);

impl<R: Runtime> Drop for AnswerGuard<R> {
    fn drop(&mut self) {
        self.0
            .state::<RatingStore>()
            .answers_in_flight
            .fetch_sub(1, Ordering::SeqCst);
    }
}

/// Call before posting an answer; keep the guard until the post is done.
pub fn answering<R: Runtime>(app: &AppHandle<R>) -> AnswerGuard<R> {
    app.state::<RatingStore>()
        .answers_in_flight
        .fetch_add(1, Ordering::SeqCst);
    AnswerGuard(app.clone())
}

/// An answer was posted successfully.
pub fn record_answer<R: Runtime>(app: &AppHandle<R>) {
    app.state::<RatingStore>()
        .change(|s| s.record_answer(now_secs()));
}

/// A sync or an answer failed.
pub fn record_error<R: Runtime>(app: &AppHandle<R>) {
    app.state::<RatingStore>()
        .change(|s| s.record_error(now_secs()));
}

/// Called after each successful poll: asks the system for the rating dialog when all rules allow
/// it and the user is looking at the window.
pub fn after_poll<R: Runtime>(app: &AppHandle<R>) {
    if !AVAILABLE {
        return;
    }
    let enabled = app.state::<AppState>().snapshot().rating_prompt;
    let visible = app
        .get_webview_window(crate::tray::MAIN_WINDOW)
        .is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
    if !visible {
        return;
    }
    let store = app.state::<RatingStore>();
    let asks = app.state::<AskCapStore>();
    let version = app.package_info().version.to_string();
    let now = now_secs();
    let mut state = store.lock();
    let moment = Moment {
        enabled,
        app_version: &version,
        now,
        uptime_secs: i64::try_from(store.started.elapsed().as_secs()).unwrap_or(i64::MAX),
        answer_in_flight: store.answers_in_flight.load(Ordering::SeqCst) > 0,
        automation: crate::automation::enabled(),
        ui_calm: store.ui_calm.load(Ordering::SeqCst),
        store_install: store_install(),
        ask_cap_open: asks.open(now),
    };
    if let Err(hold) = state.check(&moment) {
        tracing::debug!(event = "rating_held", component = "rating", reason = ?hold);
        return;
    }
    if !asks.claim(AskKind::Rating, now) {
        return;
    }
    // Counted before the call: a crash or a store error must not turn into a second request.
    state.record_request(now, &version);
    store.save(&state);
    drop(state);
    tracing::info!(event = "rating_requested", component = "rating");
    request_system(app, now);
}

/// What the settings show: whether this build can ask at all, whether the user declined, and
/// which store the "rate in the store" button opens (`None`: no button).
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct RatingStatus {
    pub available: bool,
    pub declined: bool,
    pub review_store: Option<ReviewStore>,
}

/// The store review page of this build: only store builds with a valid build-time ID.
fn review_target(
    store_build: bool,
    store: Option<ReviewStore>,
    appstore_id: Option<&str>,
    msstore_id: Option<&str>,
) -> Option<(ReviewStore, String)> {
    if !store_build {
        return None;
    }
    let store = store?;
    let id = match store {
        ReviewStore::Apple => appstore_id,
        ReviewStore::Microsoft => msstore_id,
    };
    review_url(store, id).map(|url| (store, url))
}

const fn platform_store() -> Option<ReviewStore> {
    if cfg!(target_os = "macos") {
        Some(ReviewStore::Apple)
    } else if cfg!(windows) {
        Some(ReviewStore::Microsoft)
    } else {
        None
    }
}

fn this_review_target() -> Option<(ReviewStore, String)> {
    review_target(
        cfg!(feature = "store"),
        platform_store(),
        APPSTORE_ID,
        MSSTORE_PRODUCT_ID,
    )
}

#[tauri::command]
pub fn rating_status(store: tauri::State<'_, RatingStore>) -> RatingStatus {
    RatingStatus {
        available: AVAILABLE,
        declined: store.lock().declined,
        review_store: this_review_target().map(|(store, _)| store),
    }
}

/// "Don't ask again": permanent, independent of the settings switch.
#[tauri::command]
pub fn rating_decline(store: tauri::State<'_, RatingStore>) {
    let mut state = store.lock();
    state.decline();
    store.save(&state);
}

/// The frontend reports whether the UI is calm (no onboarding or setup open, no error bar).
#[tauri::command]
pub fn set_ui_calm(store: tauri::State<'_, RatingStore>, calm: bool) {
    store.ui_calm.store(calm, Ordering::SeqCst);
}

/// Opens the app's review page in its store ("Im App Store bewerten"). Not an ask: no counter
/// changes, the shared cap stays as it is.
///
/// # Errors
/// No store link in this build, or the system could not open it.
#[tauri::command]
pub fn open_store_review(app: AppHandle) -> Result<(), CmdError> {
    let (_, url) = this_review_target()
        .ok_or_else(|| CmdError::Window("no store review link in this build".to_owned()))?;
    app.opener().open_url(url, None::<&str>).map_err(|err| {
        tracing::warn!(
            event = "integration_error",
            integration = "store_review",
            error = %err,
            "opening the store review page failed"
        );
        CmdError::Window("the store did not open".to_owned())
    })
}

#[cfg(all(feature = "store", target_os = "macos"))]
fn request_system<R: Runtime>(app: &AppHandle<R>, _requested_at: i64) {
    // macOS reports nothing back: whether the dialog showed or a review was sent is unknown.
    if let Err(err) = app.run_on_main_thread(gitoodo_scoped_folder::review::request) {
        tracing::warn!(event = "rating_request_failed", component = "rating", error = %err);
    }
}

/// Windows (MSIX). Started on the UI thread as Microsoft requires, never blocking it: the
/// store's answer arrives in a completion handler. Compile-checked only; needs a packaged run.
#[cfg(all(feature = "store", windows))]
fn request_system<R: Runtime>(app: &AppHandle<R>, requested_at: i64) {
    let handle = app.clone();
    let started = app.run_on_main_thread(move || {
        let Some(hwnd) = handle
            .get_webview_window(crate::tray::MAIN_WINDOW)
            .and_then(|w| w.hwnd().ok())
        else {
            return;
        };
        let done_app = handle.clone();
        let done = move |result: Result<gitoodo_scoped_folder::review::Outcome, String>| {
            match result {
                Ok(outcome) => record_outcome(&done_app, outcome, requested_at),
                Err(err) => {
                    tracing::warn!(event = "rating_request_failed", component = "rating", error = %err);
                }
            }
        };
        if let Err(err) = gitoodo_scoped_folder::review::request(hwnd.0 as isize, done) {
            tracing::warn!(event = "rating_request_failed", component = "rating", error = %err);
        }
    });
    if let Err(err) = started {
        tracing::warn!(event = "rating_request_failed", component = "rating", error = %err);
    }
}

#[cfg(all(feature = "store", windows))]
fn record_outcome<R: Runtime>(
    app: &AppHandle<R>,
    outcome: gitoodo_scoped_folder::review::Outcome,
    requested_at: i64,
) {
    let result = gitoodo_core::rating::StoreResult {
        status: outcome.status,
        updated_existing: outcome.updated_existing,
    };
    let withdrawn = app
        .state::<RatingStore>()
        .change(|s| s.record_result(result, requested_at, now_secs()))
        .unwrap_or(false);
    if withdrawn {
        // The dialog never reached the user: the 14-day spacing is given back as well.
        app.state::<AskCapStore>()
            .withdraw(AskKind::Rating, requested_at);
    }
    tracing::info!(
        event = "rating_outcome",
        component = "rating",
        status = outcome.status,
        updated_existing = outcome.updated_existing
    );
}

#[cfg(not(all(feature = "store", any(target_os = "macos", windows))))]
fn request_system<R: Runtime>(_app: &AppHandle<R>, _requested_at: i64) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_link_only_in_store_builds_with_an_id() {
        let apple = Some(ReviewStore::Apple);
        let ms = Some(ReviewStore::Microsoft);
        assert_eq!(review_target(false, apple, Some("123"), None), None);
        assert_eq!(review_target(true, apple, None, Some("9NBLGGH4R315")), None);
        assert_eq!(review_target(true, ms, Some("123"), None), None);
        assert_eq!(
            review_target(true, None, Some("123"), Some("9NBLGGH4R315")),
            None
        );
        assert_eq!(review_target(true, apple, Some("abc"), None), None);
        assert_eq!(
            review_target(true, apple, Some("123"), None),
            Some((
                ReviewStore::Apple,
                "macappstore://apps.apple.com/app/id123?action=write-review".to_owned()
            ))
        );
        assert_eq!(
            review_target(true, ms, None, Some("9NBLGGH4R315")),
            Some((
                ReviewStore::Microsoft,
                "ms-windows-store://review/?ProductId=9NBLGGH4R315".to_owned()
            ))
        );
    }

    #[test]
    fn the_ui_counts_as_busy_until_the_frontend_reports() {
        let dir = tempfile::tempdir().unwrap();
        let store = RatingStore::load(dir.path().to_path_buf()).unwrap();
        assert!(!store.ui_calm.load(Ordering::SeqCst));
    }
}
