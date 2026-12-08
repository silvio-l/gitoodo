//! The two styles of the main window: the regular app window (title bar, Dock or task bar entry,
//! freely resizable, remembered frame, stays open) and the panel docked to the tray icon
//! (remembered size, hidden on blur). The regular window is the default; the docked panel is the
//! user's choice (`Settings::docked`). The tray icon lives beside both.
//!
//! Closing the regular window hides it and the app keeps running in the tray. With the docked
//! panel chosen, the window is only detached for a while (header button, onboarding, setup
//! assistant) and closing it docks it again. Same window, only its style changes, so the webview
//! keeps its state. Docs: `docs/window-frame.md`, sections "Window and tray" and "Detached window".

use crate::tray::{self, MAIN_WINDOW};
use gitoodo_core::store::window::{MIN_HEIGHT, MIN_WIDTH};
use gitoodo_core::store::{
    Rect, detached::DETACHED_MIN_HEIGHT, detached::DETACHED_MIN_WIDTH, inner_areas,
    load_detached_window, place_detached, save_detached_window,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Runtime, WebviewWindow};

/// Sent with the new [`Mode`] whenever the mode changes.
pub const EVENT_WINDOW_MODE: &str = "window-mode";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Popover,
    Detached,
}

/// Managed state: the user's choice, the current mode and the frame of the detached window (loaded
/// at start, saved whenever it is left). `windowed` marks the test build's start window with the
/// docked panel chosen: logically still the popover, but a regular window in the detached frame
/// until it is attached once (#363).
pub struct WindowModeState {
    dir: PathBuf,
    /// The panel docked to the tray icon is chosen (`Settings::docked`).
    docked: Mutex<bool>,
    mode: Mutex<Mode>,
    windowed: Mutex<bool>,
    /// The window carries the onboarding's fixed frame (#617): leaving it stores no frame.
    guided: Mutex<bool>,
    frame: Mutex<Option<Rect>>,
}

/// Inner size of the onboarding window (#617), fitted to smaller screens.
pub const ONBOARDING_WIDTH: f64 = 980.0;
pub const ONBOARDING_HEIGHT: f64 = 680.0;

impl WindowModeState {
    /// Loads the stored frame; any failure leaves no frame (never fatal). The window starts in the
    /// style the user chose: the regular window, or the docked panel.
    pub fn load(dir: PathBuf, docked: bool) -> Self {
        let frame = load_detached_window(&dir)
            .map(|state| state.frame)
            .unwrap_or_else(|err| {
                tracing::warn!("detached window frame could not be loaded: {err}");
                None
            });
        Self {
            dir,
            docked: Mutex::new(docked),
            mode: Mutex::new(start_mode(docked)),
            windowed: Mutex::new(docked && cfg!(feature = "test-access")),
            guided: Mutex::new(false),
            frame: Mutex::new(frame),
        }
    }

    pub fn mode(&self) -> Mode {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn docked(&self) -> bool {
        *self.docked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_docked(&self, docked: bool) {
        *self.docked.lock().unwrap_or_else(PoisonError::into_inner) = docked;
    }

    fn guided(&self) -> bool {
        *self.guided.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_mode(&self, mode: Mode) {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = mode;
    }

    /// Whether the window currently has the detached frame: the detached window, or the test
    /// build's start window.
    pub fn in_window_frame(&self) -> bool {
        self.mode() == Mode::Detached
            || *self.windowed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_windowed(&self, windowed: bool) {
        *self.windowed.lock().unwrap_or_else(PoisonError::into_inner) = windowed;
    }

    fn set_guided(&self, guided: bool) -> bool {
        std::mem::replace(
            &mut *self.guided.lock().unwrap_or_else(PoisonError::into_inner),
            guided,
        )
    }

    fn frame(&self) -> Option<Rect> {
        *self.frame.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save_frame(&self, frame: Rect) {
        *self.frame.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
        if let Err(err) = save_detached_window(&self.dir, frame) {
            tracing::warn!("detached window frame could not be saved: {err}");
        }
    }
}

/// Current mode; the popover when the state is not managed (yet).
pub fn mode<R: Runtime>(app: &AppHandle<R>) -> Mode {
    app.try_state::<WindowModeState>()
        .map_or(Mode::Popover, |state| state.mode())
}

/// Whether the window has the detached frame (detached window, test build's start window).
pub fn in_window_frame<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<WindowModeState>()
        .is_some_and(|state| state.in_window_frame())
}

/// Work areas of all screens in logical points, the main screen first.
fn work_areas<R: Runtime>(app: &AppHandle<R>) -> Vec<Rect> {
    let primary = app.primary_monitor().ok().flatten();
    let mut monitors = app.available_monitors().unwrap_or_default();
    if let Some(primary) = &primary
        && let Some(index) = monitors
            .iter()
            .position(|m| m.position() == primary.position() && m.size() == primary.size())
    {
        let main = monitors.remove(index);
        monitors.insert(0, main);
    }
    monitors
        .iter()
        .map(|m| {
            let scale = m.scale_factor();
            let area = m.work_area();
            Rect {
                x: f64::from(area.position.x) / scale,
                y: f64::from(area.position.y) / scale,
                width: f64::from(area.size.width) / scale,
                height: f64::from(area.size.height) / scale,
            }
        })
        .collect()
}

/// Outer position and inner size of the window in logical points.
fn current_frame<R: Runtime>(window: &WebviewWindow<R>) -> Option<Rect> {
    let scale = window.scale_factor().ok()?;
    let position = window.outer_position().ok()?.to_logical::<f64>(scale);
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    Some(Rect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    })
}

/// Title bar, task bar entry and Dock icon for the detached window; the borderless, always on top
/// popover otherwise. The test build keeps its decorated, regular window in both modes.
fn style<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, detached: bool) {
    let framed = crate::frame::framed(detached);
    window.set_decorations(framed).ok();
    // Automation keeps the normal window level: Agent Desktop lists no floating window, and the
    // panel stays open on blur there anyway.
    window
        .set_always_on_top(!framed && !crate::automation::enabled())
        .ok();
    window.set_skip_taskbar(!framed).ok();
    // A new task bar button has no overlay yet (Windows): the count comes back on it.
    crate::app_badge::refresh(app);
    window
        .set_shadow(framed || crate::frame::popover_shadow())
        .ok();
    crate::frame::apply_mode(window, detached);
    let (min_width, min_height) = if detached {
        (DETACHED_MIN_WIDTH, DETACHED_MIN_HEIGHT)
    } else {
        (MIN_WIDTH, MIN_HEIGHT)
    };
    window
        .set_min_size(Some(LogicalSize::new(min_width, min_height)))
        .ok();
    if detached {
        window.set_max_size(None::<LogicalSize<f64>>).ok();
    }
    crate::app_menu::apply(app, detached);
}

/// macOS: the Dock icon (and the app menu bar) while the regular window is on screen; only the
/// menu bar icon while it is hidden or docked. A menu bar only app is not brought to the front by
/// showing a window, so the icon comes back before the window shows. Test build and automation
/// keep the regular policy (Agent Desktop lists no accessory app).
fn dock_icon<R: Runtime>(app: &AppHandle<R>, shown: bool) {
    #[cfg(target_os = "macos")]
    if !cfg!(feature = "test-access") && !crate::automation::enabled() {
        app.set_activation_policy(if shown {
            tauri::ActivationPolicy::Regular
        } else {
            tauri::ActivationPolicy::Accessory
        })
        .ok();
        // The Dock icon that comes back shows the number at once (#2092).
        if shown {
            crate::app_badge::refresh(app);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, shown);
}

/// The mode a start opens in: the docked panel when the user chose it, else the regular window.
const fn start_mode(docked: bool) -> Mode {
    if docked {
        Mode::Popover
    } else {
        Mode::Detached
    }
}

/// Whether the window stays hidden at the start. The docked panel opens on a tray click only
/// (automation opens it at once, without a click). The regular window opens at every start but
/// one at login with "only the tray icon at login" chosen: a start by hand always shows it.
#[must_use]
pub const fn start_hidden(
    docked: bool,
    automation: bool,
    at_login: bool,
    autostart_hidden: bool,
) -> bool {
    if docked {
        !automation
    } else {
        at_login && autostart_hidden
    }
}

/// Last start-up step for the window: the regular window gets its frame and shows unless `hidden`;
/// the docked panel opens only in automation mode (as the test build's start window).
pub fn open_at_start<R: Runtime>(app: &AppHandle<R>, hidden: bool) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    if state.mode() == Mode::Popover {
        if !hidden {
            place_start_window(app);
            tray::show_main(app);
        }
        return;
    }
    style(app, &window, true);
    place_frame(app, &window, state.frame());
    if hidden {
        dock_icon(app, false);
    } else {
        bring_to_front(app, &window);
    }
}

/// The user switched the docked panel on or off in the settings. Off: the panel becomes the
/// regular window at once (the settings stay in view). On: an open window stays as it is until it
/// is closed, which docks it; a hidden one docks at once.
pub fn set_docked<R: Runtime>(app: &AppHandle<R>, docked: bool) {
    let Some(state) = app.try_state::<WindowModeState>() else {
        return;
    };
    state.set_docked(docked);
    if !docked {
        if state.mode() == Mode::Popover {
            detach(app);
        }
        state.set_windowed(false);
        return;
    }
    let visible = app
        .get_webview_window(MAIN_WINDOW)
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false);
    if !visible {
        attach(app);
    }
}

/// What closing the window does, by its mode and the user's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Close {
    /// The regular window hides; the app keeps running in the tray.
    Hide,
    /// The window was only detached from the docked panel: it docks again.
    Dock,
    /// The docked panel (or the test build's start window) hides.
    HidePanel,
}

const fn close_step(mode: Mode, docked: bool) -> Close {
    match (mode, docked) {
        (Mode::Detached, false) => Close::Hide,
        (Mode::Detached, true) => Close::Dock,
        (Mode::Popover, _) => Close::HidePanel,
    }
}

/// The close button (red button, Alt+F4): the window goes, the app keeps running in the tray.
pub fn close<R: Runtime>(app: &AppHandle<R>) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    match close_step(state.mode(), state.docked()) {
        Close::Hide => {
            // The onboarding's fixed frame is not the user's frame; it stays for the next opening.
            if !state.guided()
                && let Some(frame) = current_frame(&window)
            {
                state.save_frame(frame);
            }
            window.hide().ok();
            dock_icon(app, false);
        }
        Close::Dock => attach(app),
        Close::HidePanel => {
            save_before_quit(app);
            window.hide().ok();
        }
    }
}

/// "Default size" in the settings for the regular window: the default frame centred on the main
/// screen, stored and applied at once. Nothing happens for the docked panel (it has its own size).
pub fn reset_frame<R: Runtime>(app: &AppHandle<R>) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    if state.mode() != Mode::Detached || state.guided() {
        return;
    }
    let frame = place_detached(None, &inner_areas(&work_areas(app), decoration(&window)));
    state.save_frame(frame);
    place_frame(app, &window, Some(frame));
}

/// Gives the test build's start window the detached frame (the remembered one, else the default
/// size centred on the main screen) instead of the popover size. Nothing happens in other builds.
pub fn place_start_window<R: Runtime>(app: &AppHandle<R>) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    if state.mode() != Mode::Popover || !state.in_window_frame() {
        return;
    }
    window
        .set_min_size(Some(LogicalSize::new(
            DETACHED_MIN_WIDTH,
            DETACHED_MIN_HEIGHT,
        )))
        .ok();
    window.set_max_size(None::<LogicalSize<f64>>).ok();
    place_frame(app, &window, state.frame());
}

/// Gives the window the frame `wanted` (stored, else the default) fitted to the current screens so
/// that its title bar and borders stay inside the work area too (#426). The decoration is measured
/// again after resizing, since a style change may only take effect then.
fn place_frame<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, wanted: Option<Rect>) {
    let areas = work_areas(app);
    let mut measured = decoration(window);
    for _ in 0..2 {
        set_frame(
            window,
            place_detached(wanted, &inner_areas(&areas, measured)),
        );
        let now = decoration(window);
        if (now.0 - measured.0).abs() < 0.5 && (now.1 - measured.1).abs() < 0.5 {
            break;
        }
        measured = now;
    }
}

/// Title bar and borders around the page, in logical points.
fn decoration<R: Runtime>(window: &WebviewWindow<R>) -> (f64, f64) {
    let scale = window.scale_factor().unwrap_or(1.0);
    let (w, h) = tray::frame_delta(window);
    (w / scale, h / scale)
}

fn set_frame<R: Runtime>(window: &WebviewWindow<R>, frame: Rect) {
    window
        .set_size(LogicalSize::new(frame.width, frame.height))
        .ok();
    window
        .set_position(LogicalPosition::new(frame.x, frame.y))
        .ok();
}

/// Turns the popover into the detached app window at its remembered frame and shows it; an
/// already detached window only comes to the front.
pub fn detach<R: Runtime>(app: &AppHandle<R>) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    if state.mode() == Mode::Popover {
        if state.in_window_frame() {
            // The test build's start window already is the window: it keeps its frame.
            if let Some(frame) = current_frame(&window) {
                state.save_frame(frame);
            }
        } else {
            // A width the user dragged on the popover stays its width.
            crate::window_size::remember(app, &window);
        }
        state.set_mode(Mode::Detached);
        style(app, &window, true);
        place_frame(app, &window, state.frame());
        app.emit(EVENT_WINDOW_MODE, Mode::Detached).ok();
    }
    bring_to_front(app, &window);
}

/// The onboarding's own window (#617): the popover or the regular window takes a fixed frame,
/// centred on the main screen, and comes to the front. The stored detached frame stays as it was
/// (a regular window's current frame is stored first). A window already in the onboarding's frame
/// only comes to the front.
pub fn open_onboarding<R: Runtime>(app: &AppHandle<R>) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    let wanted = || work_areas(app).first().map(|main| onboarding_frame(*main));
    if state.mode() == Mode::Popover {
        if !state.in_window_frame() {
            crate::window_size::remember(app, &window);
        }
        state.set_guided(true);
        state.set_mode(Mode::Detached);
        style(app, &window, true);
        place_frame(app, &window, wanted());
        app.emit(EVENT_WINDOW_MODE, Mode::Detached).ok();
    } else if !state.guided() {
        if state.frame().is_some()
            && window.is_visible().unwrap_or(false)
            && let Some(frame) = current_frame(&window)
        {
            state.save_frame(frame);
        }
        state.set_guided(true);
        place_frame(app, &window, wanted());
    }
    bring_to_front(app, &window);
}

/// The onboarding frame centred in `area`, never larger than it.
fn onboarding_frame(area: Rect) -> Rect {
    let width = ONBOARDING_WIDTH.min(area.width);
    let height = ONBOARDING_HEIGHT.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2.0,
        y: area.y + (area.height - height) / 2.0,
        width,
        height,
    }
}

/// Back to the tray popover: stores the detached frame, hides the window and restores the popover
/// style. The app keeps running with its tray icon. Nothing happens in popover mode.
pub fn attach<R: Runtime>(app: &AppHandle<R>) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    if state.mode() != Mode::Detached {
        return;
    }
    // The onboarding's fixed frame is not the user's window frame (#617).
    if !state.set_guided(false)
        && let Some(frame) = current_frame(&window)
    {
        state.save_frame(frame);
    }
    window.hide().ok();
    dock_icon(app, false);
    state.set_mode(Mode::Popover);
    state.set_windowed(false);
    style(app, &window, false);
    // The popover opens in its own size again, not in the detached frame.
    tray::size_main(app, &window);
    app.emit(EVENT_WINDOW_MODE, Mode::Popover).ok();
}

/// Stores the detached frame (also of the test build's start window) before the app quits (the
/// window closes without `attach`) or the test build hides its start window.
pub fn save_before_quit<R: Runtime>(app: &AppHandle<R>) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    if state.in_window_frame() {
        let guided = *state.guided.lock().unwrap_or_else(PoisonError::into_inner);
        if !guided && let Some(frame) = current_frame(&window) {
            state.save_frame(frame);
        }
    } else {
        // The popover's size the user dragged survives the quit even if it was never hidden.
        crate::window_size::remember(app, &window);
    }
}

/// Shows, restores and focuses the window without moving it (detached window, test build). The
/// regular window brings its Dock icon back first.
pub fn bring_to_front<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>) {
    if mode(app) == Mode::Detached {
        dock_icon(app, true);
    }
    window.show().ok();
    window.unminimize().ok();
    window.set_focus().ok();
    app.emit(tray::EVENT_WINDOW_OPENED, ()).ok();
}

#[tauri::command]
pub fn detach_window<R: Runtime>(app: AppHandle<R>) {
    detach(&app);
}

#[tauri::command]
pub fn attach_window<R: Runtime>(app: AppHandle<R>) {
    attach(&app);
}

#[tauri::command]
pub fn onboarding_window<R: Runtime>(app: AppHandle<R>) {
    open_onboarding(&app);
}

/// What ending the onboarding does to the window, by its current mode and onboarding frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    /// Still the popover (the onboarding window never opened): detach like the header button.
    Detach,
    /// The onboarding's fixed frame: take the user's window frame, then come to the front.
    Refit,
    /// Already the regular detached window: only come to the front.
    Front,
}

fn finish_step(mode: Mode, guided: bool) -> Finish {
    match (mode, guided) {
        (Mode::Popover, _) => Finish::Detach,
        (Mode::Detached, true) => Finish::Refit,
        (Mode::Detached, false) => Finish::Front,
    }
}

/// End of the onboarding, with or without the setup assistant: the onboarding window becomes the
/// regular detached window (remembered frame, else the default centred) and stays in front, so the
/// overview and the introduction tour follow in it. Closing it returns to the tray as usual.
///
/// It never goes back to the tray panel here: on macOS that switch makes the app an accessory app,
/// which resigns it active, and the resulting blur dismissed the freshly shown panel at once, so
/// nothing appeared after "Zum Überblick".
pub fn finish_onboarding<R: Runtime>(app: &AppHandle<R>) {
    let (Some(window), Some(state)) = (
        app.get_webview_window(MAIN_WINDOW),
        app.try_state::<WindowModeState>(),
    ) else {
        return;
    };
    let guided = *state.guided.lock().unwrap_or_else(PoisonError::into_inner);
    match finish_step(state.mode(), guided) {
        Finish::Detach => detach(app),
        Finish::Refit => {
            // The onboarding's fixed frame is not the user's window frame: it is not stored.
            state.set_guided(false);
            place_frame(app, &window, state.frame());
            bring_to_front(app, &window);
        }
        Finish::Front => bring_to_front(app, &window),
    }
}

#[tauri::command]
pub fn finish_onboarding_window<R: Runtime>(app: AppHandle<R>) {
    finish_onboarding(&app);
}

#[tauri::command]
pub fn get_window_mode<R: Runtime>(app: AppHandle<R>) -> Mode {
    mode(&app)
}

#[cfg(test)]
mod onboarding_tests {
    use super::*;

    #[test]
    fn onboarding_frame_is_centred_and_fits() {
        let area = Rect {
            x: 0.0,
            y: 25.0,
            width: 1440.0,
            height: 875.0,
        };
        let f = onboarding_frame(area);
        assert_eq!((f.width, f.height), (ONBOARDING_WIDTH, ONBOARDING_HEIGHT));
        assert!((f.x - 230.0).abs() < 0.01 && (f.y - 122.5).abs() < 0.01);
        let small = onboarding_frame(Rect {
            x: 10.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        });
        assert_eq!(
            (small.x, small.y, small.width, small.height),
            (10.0, 0.0, 800.0, 600.0)
        );
    }

    #[test]
    fn the_regular_window_is_the_default_and_docking_is_a_choice() {
        assert_eq!(start_mode(false), Mode::Detached);
        assert_eq!(start_mode(true), Mode::Popover);
    }

    #[test]
    fn only_a_start_at_login_may_stay_in_the_tray() {
        // Regular window: a start by hand always shows it, also with the hidden login start chosen.
        assert!(!start_hidden(false, false, false, true));
        assert!(!start_hidden(false, false, true, false));
        assert!(start_hidden(false, false, true, true));
        // Automation honours the choice too (a test starts with the login flag to check it).
        assert!(start_hidden(false, true, true, true));
        assert!(!start_hidden(false, true, false, false));
        // Docked panel: it opens on a tray click; automation opens it without one.
        assert!(start_hidden(true, false, false, false));
        assert!(!start_hidden(true, true, false, false));
    }

    #[test]
    fn closing_never_quits() {
        assert_eq!(close_step(Mode::Detached, false), Close::Hide);
        assert_eq!(close_step(Mode::Detached, true), Close::Dock);
        assert_eq!(close_step(Mode::Popover, false), Close::HidePanel);
        assert_eq!(close_step(Mode::Popover, true), Close::HidePanel);
    }

    #[test]
    fn finishing_the_onboarding_ends_in_the_detached_window() {
        // Never back to the tray panel: every case leaves a visible, regular window.
        assert_eq!(finish_step(Mode::Popover, false), Finish::Detach);
        assert_eq!(finish_step(Mode::Popover, true), Finish::Detach);
        assert_eq!(finish_step(Mode::Detached, true), Finish::Refit);
        assert_eq!(finish_step(Mode::Detached, false), Finish::Front);
    }
}
