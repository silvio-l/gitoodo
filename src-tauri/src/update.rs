//! Updates of direct builds. Compiled only into direct builds; store builds (Mac App Store,
//! Microsoft Store) neither register nor contain it.
//!
//! Every direct build checks for a newer release on request. The direct macOS build also
//! installs it itself (#1569, `gitoodo_core::self_update`): "Update now" in Settings → About
//! downloads, checks (SHA-256, Developer ID signature of the Gitoodo team, Gatekeeper, version),
//! replaces the bundle and restarts. With "Update automatically" (on by default, explained once
//! in the window before it acts) the app checks after its start and every few hours, prepares a
//! new release by itself and restarts on it once the window is closed, or right away when the
//! person says so. There is one channel: the latest release.

use std::sync::Mutex;
use std::time::Duration;

use gitoodo_core::self_update::{self, Refusal, Staged, Trust, UpdateError};
use gitoodo_core::update::{UpdateOutcome, check};
use serde::Serialize;
use tauri::{AppHandle, Manager as _, Runtime};

use crate::commands::AppState;

/// Compares the running version with the latest published release. Never fails: offline and
/// unusable answers are outcomes the UI words calmly.
#[tauri::command]
pub async fn check_for_updates() -> UpdateOutcome {
    check(gitoodo_core::version()).await
}

/// Where an in-app update stands, as the window shows it (`kind` discriminates).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Phase {
    Idle,
    /// Downloading and checking `version` (empty while the release is still being looked up).
    Preparing {
        version: String,
    },
    /// `version` is checked and waits for the restart (the automatic update while the window
    /// is open).
    Ready {
        version: String,
    },
    /// Replacing the app and restarting.
    Installing {
        version: String,
    },
    /// The last attempt failed; nothing changed.
    Failed {
        reason: Refusal,
    },
}

/// What the window needs to know about the in-app update.
#[derive(Clone, Debug, Serialize)]
pub struct SelfUpdateState {
    /// This copy can replace itself (direct macOS build in a writable app folder).
    pub supported: bool,
    pub phase: Phase,
}

/// The update state of this app run.
#[derive(Default)]
pub struct SelfUpdate {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    phase: Option<Phase>,
    staged: Option<Staged>,
    busy: bool,
}

fn lock(m: &Mutex<Inner>) -> std::sync::MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl SelfUpdate {
    fn phase(&self) -> Phase {
        lock(&self.inner).phase.clone().unwrap_or(Phase::Idle)
    }

    fn set(&self, phase: Phase) {
        lock(&self.inner).phase = Some(phase);
    }

    /// Takes the one slot for an attempt; `false` while another one runs.
    fn begin(&self) -> bool {
        let mut inner = lock(&self.inner);
        if inner.busy {
            return false;
        }
        inner.busy = true;
        true
    }

    fn end(&self) {
        lock(&self.inner).busy = false;
    }
}

/// The bundle this app may replace, or why not. Only the direct macOS build outside the test
/// build and the automation mode replaces itself.
fn target() -> Result<std::path::PathBuf, UpdateError> {
    let refuse = |why: &str| {
        Err(UpdateError {
            kind: Refusal::Location,
            detail: why.to_owned(),
        })
    };
    if !cfg!(target_os = "macos") {
        return refuse("only the direct macOS build updates itself");
    }
    if crate::automation::enabled() {
        return refuse("the test and automation runs never replace an installed app");
    }
    let exe = std::env::current_exe().map_err(|e| UpdateError {
        kind: Refusal::Location,
        detail: e.to_string(),
    })?;
    self_update::target_of(&exe)
}

/// Whether this copy can update itself and where an update stands.
#[tauri::command]
pub fn self_update_state(app: AppHandle) -> SelfUpdateState {
    SelfUpdateState {
        supported: target().is_ok(),
        phase: app.state::<SelfUpdate>().phase(),
    }
}

fn log_failure(err: &UpdateError, automatic: bool) {
    tracing::warn!(
        event = "self_update.failed",
        reason = ?err.kind,
        automatic,
        detail = %err.detail,
        "the in-app update did not happen; nothing changed"
    );
}

/// Downloads and checks the newest release. `Ok(None)` when nothing newer is published.
async fn prepare(state: &SelfUpdate) -> Result<Option<Staged>, UpdateError> {
    let current = gitoodo_core::version();
    let package = match self_update::fetch_package(current).await {
        Ok(package) => package,
        Err(err) if err.kind == Refusal::NoPackage => return Ok(None),
        Err(err) => return Err(err),
    };
    state.set(Phase::Preparing {
        version: package.version.clone(),
    });
    tracing::info!(event = "self_update.download", version = %package.version, "downloading the update");
    self_update::stage(&package, current, &Trust::release())
        .await
        .map(Some)
}

/// Replaces the bundle with `staged` and restarts the app on it. Returns only when that fails.
fn install_and_restart<R: Runtime>(app: &AppHandle<R>, staged: &Staged) -> Result<(), UpdateError> {
    let target = target()?;
    app.state::<SelfUpdate>().set(Phase::Installing {
        version: staged.version.clone(),
    });
    self_update::swap(&staged.app, &target)?;
    if let Ok(dir) = gitoodo_core::paths::config_dir() {
        self_update::record_version(&dir, &staged.version);
    }
    tracing::info!(
        event = "self_update.installed",
        version = %staged.version,
        "update installed, restarting"
    );
    gitoodo_core::logging::flush();
    // The new start restarts the background services on the new bundle
    // (`setup::refresh_outdated_services`), as after `install.sh`.
    app.restart();
}

/// "Update now": downloads, checks, installs and restarts, or installs the release the
/// automatic update already prepared. Returns the phase when it did not restart.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Phase {
    let state = app.state::<SelfUpdate>();
    if let Err(err) = target() {
        log_failure(&err, false);
        state.set(Phase::Failed { reason: err.kind });
        return state.phase();
    }
    if !state.begin() {
        return state.phase();
    }
    let ready = lock(&state.inner).staged.take();
    if ready.is_none() {
        // The window shows "checking" until the release is known.
        state.set(Phase::Preparing {
            version: String::new(),
        });
    }
    let staged = match ready {
        Some(staged) => Ok(Some(staged)),
        None => prepare(&state).await,
    };
    let result = match staged {
        Ok(Some(staged)) => install_and_restart(&app, &staged),
        Ok(None) => {
            state.set(Phase::Idle);
            state.end();
            return state.phase();
        }
        Err(err) => Err(err),
    };
    if let Err(err) = result {
        log_failure(&err, false);
        state.set(Phase::Failed { reason: err.kind });
    }
    state.end();
    state.phase()
}

/// First automatic check after the start, then every few hours.
const FIRST: Duration = Duration::from_secs(90);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How often a prepared update looks whether the window is closed.
const READY_TICK: Duration = Duration::from_secs(30);

fn automatic_on<R: Runtime>(app: &AppHandle<R>) -> bool {
    let settings = app.state::<AppState>().snapshot();
    settings.auto_update && settings.auto_update_explained
}

/// The automatic update (#1569): only where the app can replace itself and only once the
/// window explained it; switching it off stops it at the next look.
pub fn start_auto<R: Runtime>(app: &AppHandle<R>) {
    app.manage(SelfUpdate::default());
    if target().is_err() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST).await;
        let mut next_check = std::time::Instant::now();
        loop {
            if automatic_on(&app) {
                let staged = lock(&app.state::<SelfUpdate>().inner).staged.is_some();
                if !staged && std::time::Instant::now() >= next_check {
                    next_check = std::time::Instant::now() + EVERY;
                    auto_prepare(&app).await;
                }
                auto_restart_when_closed(&app);
            }
            tokio::time::sleep(READY_TICK).await;
        }
    });
}

async fn auto_prepare<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<SelfUpdate>();
    if !state.begin() {
        return;
    }
    match prepare(&state).await {
        Ok(Some(staged)) => {
            tracing::info!(event = "self_update.ready", version = %staged.version, "update ready");
            state.set(Phase::Ready {
                version: staged.version.clone(),
            });
            lock(&state.inner).staged = Some(staged);
        }
        Ok(None) => state.set(Phase::Idle),
        // Offline is no failure: the next look tries again.
        Err(err) if err.kind == Refusal::Offline => state.set(Phase::Idle),
        Err(err) => {
            log_failure(&err, true);
            state.set(Phase::Failed { reason: err.kind });
        }
    }
    state.end();
}

/// A prepared update restarts the app only while its window is closed, so nobody loses what
/// they are typing; "Restart now" in the window does it at once.
fn auto_restart_when_closed<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<SelfUpdate>();
    if crate::tray::main_visible(app) || !state.begin() {
        return;
    }
    let staged = lock(&state.inner).staged.take();
    if let Some(staged) = staged
        && let Err(err) = install_and_restart(app, &staged)
    {
        log_failure(&err, true);
        state.set(Phase::Failed { reason: err.kind });
    }
    state.end();
}
