//! Quitting while background services run (#737). "Quit" in the tray and Cmd+Q in the app menu
//! come here instead of exiting at once: with registered services that run, the app asks whether
//! they keep running or stop as well (or follows the remembered choice). A stop is real: the
//! services are switched off in their service manager until the next app start, which brings them
//! back in orchestrator mode. Whether the orchestrator then dispatches is its on/off switch
//! (`paused` in the control state, owned by `crate::human_control`), which the dispatcher follows
//! itself; this module only reads it, for the dialog and the tray. The tray says when services
//! run in the background.
//!
//! Store builds have no services, so quitting there never asks.
//!
//! Every way of quitting through here first lets the window save what is typed in the settings
//! (#1346): it gets [`EVENT_SAVE_BEFORE_QUIT`], saves, and answers with [`quit_saved`]; the app
//! waits for that at most [`SAVE_WAIT`]. A settings form with an edit that only its own "Save"
//! stores keeps it as a draft (#1386); with such a draft the window answers [`quit_hold`] first,
//! asks whether to discard it, and then quits ([`quit_saved`]) or stays ([`quit_stay`]).
//! The decisions and the service manager commands live in `gitoodo_core::service_control`.

use crate::commands::AppState;
use crate::error::CmdError;
use gitoodo_core::service_control::{self, QuitChoice, QuitPlan, ServiceProcess};
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter as _, Manager as _, Runtime, State};
use tokio::sync::mpsc;

/// Emitted with a [`QuitRequest`] when the window shows the quit choice.
pub const EVENT_QUIT_REQUESTED: &str = "quit-requested";

/// Emitted right before the app quits: the window saves what is typed, then calls [`quit_saved`].
pub const EVENT_SAVE_BEFORE_QUIT: &str = "save-before-quit";

/// The longest a quit waits for the window's saves; a bit more than the window itself waits.
const SAVE_WAIT: Duration = Duration::from_secs(3);

/// The window's answers to [`EVENT_SAVE_BEFORE_QUIT`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveAnswer {
    /// Saved: the quit goes on.
    Saved,
    /// The window asks about unsaved drafts first: wait without a limit (#1386).
    Hold,
    /// The user keeps the drafts: the app does not quit.
    Stay,
}

/// The quit waiting for the window's answers, if one does.
static SAVED: Mutex<Option<mpsc::UnboundedSender<SaveAnswer>>> = Mutex::new(None);

/// Seconds between two looks at the services for the tray state.
const TRAY_POLL_SECS: u64 = 20;

/// Whether registered services run (or are about to restart), for the tray state.
static BACKGROUND_ACTIVE: AtomicBool = AtomicBool::new(false);

/// What the quit dialog shows.
#[derive(Debug, Clone, Serialize)]
pub struct QuitRequest {
    pub services: Vec<ServiceProcess>,
    /// The orchestrator switch is off: running services dispatch nothing (#735).
    pub paused: bool,
    /// Why a remembered "stop everything" did not work; the dialog then asks.
    pub error: Option<String>,
}

/// Whether this build can have background services at all.
const fn services_supported() -> bool {
    !cfg!(feature = "store")
}

/// Whether the tray shows "services run in the background".
pub fn background_active() -> bool {
    BACKGROUND_ACTIVE.load(Ordering::Relaxed)
}

/// Process state of every service (blocking); empty in the store build.
fn processes() -> Vec<ServiceProcess> {
    if services_supported() {
        service_control::processes()
    } else {
        Vec::new()
    }
}

/// Stores the tray state and rebuilds the tray menu when it changed.
fn note_active<R: Runtime>(app: &AppHandle<R>, services: &[ServiceProcess]) {
    let active = service_control::any_active(services);
    if BACKGROUND_ACTIVE.swap(active, Ordering::Relaxed) != active {
        crate::tray::apply_texts(app);
    }
}

/// Quits the app now, keeping the window size and frame the user dragged. The window saves what
/// is typed in the settings first (#1346); without a window, or when it does not answer within
/// [`SAVE_WAIT`], the app quits all the same. A window that asks about unsaved drafts (#1386)
/// holds the quit until the user answers, and can call it off.
pub fn exit_now<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if app.get_webview_window(crate::tray::MAIN_WINDOW).is_some() {
            let (tx, rx) = mpsc::unbounded_channel();
            if let Ok(mut waiting) = SAVED.lock() {
                *waiting = Some(tx);
            }
            if app.emit(EVENT_SAVE_BEFORE_QUIT, ()).is_ok() {
                match wait_for_window(rx, SAVE_WAIT).await {
                    Waited::Quit => {}
                    Waited::Timeout => tracing::warn!(
                        event = "quit",
                        result = "save_timeout",
                        "quit without the window's saves"
                    ),
                    Waited::Stay => {
                        tracing::info!(event = "quit", result = "kept_drafts", "quit called off");
                        return;
                    }
                }
            }
        }
        crate::window_mode::save_before_quit(&app);
        app.exit(0);
    });
}

/// How the wait for the window ended.
#[derive(Debug, PartialEq, Eq)]
enum Waited {
    Quit,
    Timeout,
    /// The user kept the drafts, or a newer quit took over the window's answers.
    Stay,
}

/// Waits for the window: `limit` for its saves, without a limit once it holds the quit.
async fn wait_for_window(mut rx: mpsc::UnboundedReceiver<SaveAnswer>, limit: Duration) -> Waited {
    let mut held = false;
    loop {
        let answer = if held {
            rx.recv().await
        } else {
            match tokio::time::timeout(limit, rx.recv()).await {
                Ok(answer) => answer,
                Err(_) => return Waited::Timeout,
            }
        };
        match answer {
            Some(SaveAnswer::Saved) => return Waited::Quit,
            Some(SaveAnswer::Hold) => held = true,
            Some(SaveAnswer::Stay) | None => return Waited::Stay,
        }
    }
}

fn answer(answer: SaveAnswer) {
    let Ok(mut waiting) = SAVED.lock() else {
        return;
    };
    if let Some(tx) = waiting.as_ref() {
        tx.send(answer).ok();
    }
    if answer != SaveAnswer::Hold {
        waiting.take();
    }
}

/// The window's answer to [`EVENT_SAVE_BEFORE_QUIT`]: what was typed is saved, the quit goes on.
#[tauri::command]
pub fn quit_saved() {
    answer(SaveAnswer::Saved);
}

/// The window asks whether to discard unsaved drafts (#1386): the quit waits for the answer, and
/// the window comes to the front so the question is seen.
#[tauri::command]
pub fn quit_hold(app: AppHandle) {
    answer(SaveAnswer::Hold);
    crate::tray::show_main(&app);
}

/// The user keeps the unsaved drafts (#1386): the app does not quit.
#[tauri::command]
pub fn quit_stay() {
    answer(SaveAnswer::Stay);
}

/// "Quit" from the tray or the app menu: exits, stops the services first, or asks.
pub fn request<R: Runtime>(app: &AppHandle<R>) {
    if !services_supported() {
        exit_now(app);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let services = processes();
        let choice = app
            .try_state::<AppState>()
            .map(|state| state.snapshot().quit_services)
            .unwrap_or_default();
        match service_control::quit_plan(choice, service_control::any_active(&services)) {
            QuitPlan::Exit => exit_now(&app),
            QuitPlan::StopThenExit => match service_control::stop_all_here() {
                Ok(()) => {
                    tracing::info!(event = "quit", services = "stopped", "services stopped");
                    exit_now(&app);
                }
                Err(err) => {
                    tracing::warn!(event = "quit", result = "stop_failed", error = %err, "services not stopped");
                    ask(&app, processes(), Some(err));
                }
            },
            QuitPlan::Ask => ask(&app, services, None),
        }
    });
}

fn ask<R: Runtime>(app: &AppHandle<R>, services: Vec<ServiceProcess>, error: Option<String>) {
    crate::tray::show_main(app);
    let paused = crate::human_control::is_paused(app);
    app.emit(
        EVENT_QUIT_REQUESTED,
        QuitRequest {
            services,
            paused,
            error,
        },
    )
    .ok();
}

fn stop_failed(message: String) -> CmdError {
    crate::orchestrator::error("stop_failed", message)
}

/// The answer of the quit dialog: `keep_running` or `stop_all`, optionally remembered (then the
/// dialog does not come again; Settings › General changes it). Quits the app on success; a
/// failed stop is returned and the app keeps running.
#[tauri::command]
pub async fn quit_app(
    app: AppHandle,
    state: State<'_, AppState>,
    choice: QuitChoice,
    remember: bool,
) -> Result<(), CmdError> {
    if choice == QuitChoice::Ask {
        return Err(stop_failed("a quit choice is needed".to_owned()));
    }
    if remember {
        state.update(|settings| {
            settings.quit_services = choice;
            Ok(())
        })?;
        tracing::info!(
            event = "settings_changed",
            keys = "quit_services",
            "settings changed"
        );
    }
    if choice == QuitChoice::StopAll && services_supported() {
        tauri::async_runtime::spawn_blocking(service_control::stop_all_here)
            .await
            .map_err(|e| stop_failed(e.to_string()))?
            .map_err(stop_failed)?;
        tracing::info!(event = "quit", services = "stopped", "services stopped");
    } else {
        tracing::info!(event = "quit", services = "kept", "services keep running");
    }
    exit_now(&app);
    Ok(())
}

/// Each service with its real process state (running, restarting, stopped, off).
#[tauri::command]
pub async fn service_processes(app: AppHandle) -> Vec<ServiceProcess> {
    let services = tauri::async_runtime::spawn_blocking(processes)
        .await
        .unwrap_or_default();
    note_active(&app, &services);
    services
}

/// Stops every registered service until the next app start (tray "Stop services", status).
pub fn stop_services<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<ServiceProcess>, String> {
    if !services_supported() {
        return Ok(Vec::new());
    }
    let result = service_control::stop_all_here();
    let services = processes();
    note_active(app, &services);
    result.map(|()| services)
}

/// Switches the registered services on again and starts them.
pub fn resume_services<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<ServiceProcess>, String> {
    if !services_supported() {
        return Ok(Vec::new());
    }
    let result = service_control::resume_all_here();
    let services = processes();
    note_active(app, &services);
    result.map(|()| services)
}

/// Tray "Stop services" / "Start services", off the main thread.
pub fn tray_set_running<R: Runtime>(app: &AppHandle<R>, running: bool) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = if running {
            resume_services(&app)
        } else {
            stop_services(&app)
        };
        if let Err(err) = result {
            tracing::warn!(event = "services", running, error = %err, "tray service switch failed");
        }
    });
}

/// At app start: brings the services in line with the orchestrator switch (services stopped by
/// "Quit everything" come back while it is on; the dispatcher stops while it is off), then
/// watches them for the tray state. Blocking work runs off the main thread.
pub fn spawn_launch<R: Runtime>(app: &AppHandle<R>) {
    if !services_supported() {
        crate::launch_state::none();
        return;
    }
    crate::launch_state::begin();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mode = app
            .try_state::<AppState>()
            .map(|state| state.snapshot().app_mode)
            .unwrap_or_default();
        // An app update leaves the old service binary running: replace it and restart (#529).
        // Before the launch step, so both never work on the same agent at once.
        let mut restarted =
            tauri::async_runtime::spawn_blocking(crate::setup::refresh_outdated_services)
                .await
                .unwrap_or(false);
        // The test build shares the service labels with an installed release: it never changes
        // their state on its own.
        if !cfg!(feature = "test-access") {
            let wanted = service_control::services_wanted(mode);
            let notes = tauri::async_runtime::spawn_blocking(move || {
                service_control::apply_launch_here(wanted)
            })
            .await
            .unwrap_or_default();
            restarted |= !notes.is_empty();
            for note in notes {
                tracing::info!(event = "services_launch", note = %note, "stopped services back at start");
            }
        }
        // The start dialog (#1421) counts the services' activity from here on.
        crate::launch_state::finish(restarted);
        loop {
            let services = tauri::async_runtime::spawn_blocking(processes)
                .await
                .unwrap_or_default();
            note_active(&app, &services);
            tokio::time::sleep(Duration::from_secs(TRAY_POLL_SECS)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_saved_answer_quits() {
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(SaveAnswer::Saved).ok();
        assert_eq!(
            wait_for_window(rx, Duration::from_millis(50)).await,
            Waited::Quit
        );
    }

    #[tokio::test]
    async fn a_silent_window_times_out() {
        let (_tx, rx) = mpsc::unbounded_channel();
        assert_eq!(
            wait_for_window(rx, Duration::from_millis(20)).await,
            Waited::Timeout
        );
    }

    #[tokio::test]
    async fn a_held_quit_waits_past_the_limit_for_the_answer() {
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(SaveAnswer::Hold).ok();
        let answer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            tx.send(SaveAnswer::Saved).ok();
        });
        assert_eq!(
            wait_for_window(rx, Duration::from_millis(10)).await,
            Waited::Quit
        );
        answer.await.ok();
    }

    #[tokio::test]
    async fn kept_drafts_call_the_quit_off() {
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(SaveAnswer::Hold).ok();
        tx.send(SaveAnswer::Stay).ok();
        assert_eq!(
            wait_for_window(rx, Duration::from_millis(10)).await,
            Waited::Stay
        );
    }

    #[tokio::test]
    async fn a_newer_quit_takes_over_a_held_one() {
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(SaveAnswer::Hold).ok();
        drop(tx);
        assert_eq!(
            wait_for_window(rx, Duration::from_millis(10)).await,
            Waited::Stay
        );
    }
}
