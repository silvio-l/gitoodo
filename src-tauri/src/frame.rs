//! Window frame of the popover: native vibrancy with rounded corners in the direct macOS build,
//! an opaque window with rounded corners in the Mac App Store build, a calm solid frame
//! everywhere else. Decision and reasons: `docs/window-frame.md`.
//!
//! The main window is declared in `tauri.conf.json` with `"create": false` and built here, so
//! transparency (fixed at creation) depends on the build: only the direct macOS build gets a
//! transparent webview. The store build never asks for it, so the webview keeps drawing its own
//! background and no private WebKit key is touched; its corners are clipped natively instead.

use crate::permissions::Platform;
use crate::tray::MAIN_WINDOW;
use gitoodo_core::store::WindowSize;
use tauri::utils::config::WindowEffectsConfig;
use tauri::window::{Effect, EffectState};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow, WebviewWindowBuilder};

/// Corner radius of the material in points; the webview mirrors it as `--radius-window`.
pub const CORNER_RADIUS: f64 = 12.0;

/// How the window frame is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// Transparent window over Liquid Glass or the popover material, rounded, without the
    /// square window shadow.
    Vibrancy,
    /// Opaque page clipped to rounded corners by the content view's layer, with the window
    /// shadow (Mac App Store build: public API only).
    Rounded,
    /// Opaque window, the page paints a solid background (Windows 11 rounds it via DWM).
    Solid,
}

impl Frame {
    /// Value of `data-frame` on `<html>`; tokens.css only lets the material show for `vibrancy`.
    #[must_use]
    pub const fn attribute(self) -> &'static str {
        match self {
            Self::Vibrancy => "vibrancy",
            // The page is the same solid ground; only the native layer rounds it.
            Self::Rounded | Self::Solid => "solid",
        }
    }
}

/// Vibrancy only on macOS outside the store: a transparent webview needs WebKit's private
/// `drawsBackground` key, which App Store review rejects. The store build keeps the opaque
/// webview and only rounds the window.
#[must_use]
pub const fn frame_for(os: Platform, store: bool) -> Frame {
    match (os, store) {
        (Platform::Mac, false) => Frame::Vibrancy,
        (Platform::Mac, true) => Frame::Rounded,
        _ => Frame::Solid,
    }
}

/// Native effect behind the page.
///
/// Popover: Liquid Glass on macOS 26 and later, the popover material on older systems (Tauri
/// picks the first effect the system has), rounded to `CORNER_RADIUS`. Active even while the
/// window is not key (the popover hides on blur anyway, this avoids a grey flash while it fades).
///
/// Detached window: the system draws title bar, frame and corners, so the material fills the
/// content area square. It is the plain window background material that follows the active
/// state like any app window; a glass panel would show its own edge inside the frame.
fn vibrancy_effects(detached: bool) -> WindowEffectsConfig {
    if detached {
        WindowEffectsConfig {
            effects: vec![Effect::UnderWindowBackground],
            state: Some(EffectState::FollowsWindowActiveState),
            radius: None,
            ..WindowEffectsConfig::default()
        }
    } else {
        WindowEffectsConfig {
            effects: vec![Effect::LiquidGlassRegular, Effect::Popover],
            state: Some(EffectState::Active),
            radius: Some(CORNER_RADIUS),
            ..WindowEffectsConfig::default()
        }
    }
}

/// Corner radius the store build clips the content view to: the popover is rounded, the detached
/// window keeps its native corners (a clip below the title bar would show gaps at the top).
const fn clip_radius(detached: bool) -> f64 {
    if detached { 0.0 } else { CORNER_RADIUS }
}

/// Whether the window carries the system title bar and frame: the detached window, and the test
/// build in both modes (it keeps its decorated, regular window). A framed window gets the square
/// window material or no clip, so its content meets the title bar without rounded corners.
#[must_use]
pub const fn framed(detached: bool) -> bool {
    detached || cfg!(feature = "test-access")
}

/// Builds the hidden main window from its `tauri.conf.json` entry with the frame of this build:
/// the regular window's frame when `detached`, else the docked panel's in the remembered `size`
/// (fitted to the screen each time it opens, see `tray::place_main`). The style is fixed before
/// the page loads, so its first paint already fits the title bar.
///
/// # Errors
/// The window entry is missing or the window cannot be created.
pub fn create_main<R: Runtime>(
    app: &AppHandle<R>,
    size: WindowSize,
    detached: bool,
) -> tauri::Result<WebviewWindow<R>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN_WINDOW)
        .ok_or_else(|| tauri::Error::WindowNotFound)?
        .clone();
    let frame = current();
    let framed = framed(detached);
    // Runs after <html> exists and before any stylesheet, so the first paint already fits.
    let mut script = format!(
        "document.documentElement.dataset.frame = \"{}\";",
        frame.attribute()
    );
    if crate::automation::mirrors_test_ids() {
        // The webview mirrors test ids into the accessibility tree only then (`testAccess.ts`).
        script.push_str("document.documentElement.dataset.automation = \"1\";");
    } else if crate::automation::enabled() {
        // A screen-reader pass of the test build hears the page's own roles (#1163).
        script.push_str("document.documentElement.dataset.realRoles = \"1\";");
    }
    #[cfg(feature = "test-access")]
    if crate::test_showcase::weekly_review_due() {
        // The page last offered the review long ago, so the review card shows.
        script.push_str("localStorage.setItem(\"gitoodo.weeklyReview.week\", \"1\");");
    }
    if framed {
        // The page drops the popover's drawn corners under the title bar (tokens.css).
        script.push_str("document.documentElement.dataset.decorated = \"1\";");
    }
    if framed && overlay_title_bar() {
        script.push_str(TITLE_BAR_ON);
    }
    let builder = WebviewWindowBuilder::from_config(app, &config)?
        .initialization_script(script)
        .inner_size(size.width, size.height);
    let builder = match frame {
        // No popover shadow: macOS derives it from the square window, not the rounded material.
        Frame::Vibrancy => builder
            .transparent(true)
            .shadow(framed)
            .effects(vibrancy_effects(framed)),
        Frame::Rounded | Frame::Solid => builder,
    };
    // Agent Desktop lists no floating window (see `window_mode::style`).
    let builder = if crate::automation::enabled() {
        builder.always_on_top(false)
    } else {
        builder
    };
    // The regular window: title bar, Dock or task bar entry, a normal window level.
    let builder = if detached {
        builder
            .decorations(true)
            .always_on_top(false)
            .skip_taskbar(false)
    } else {
        builder
    };
    #[cfg(feature = "test-access")]
    let builder = builder
        .decorations(true)
        .always_on_top(false)
        .skip_taskbar(false);
    // A test instance with its own config folder gets its own page storage too (#1191).
    #[cfg(feature = "test-access")]
    let builder = match crate::app_dirs::isolated().then(|| crate::app_dirs::config_dir(app)) {
        Some(Ok(dir)) => isolated_storage(builder, &dir),
        _ => builder,
    };
    let window = builder.build()?;
    if frame == Frame::Rounded {
        round(&window, clip_radius(framed));
    }
    if framed && frame != Frame::Solid {
        background(&window, true);
    }
    title_bar(&window, framed);
    Ok(window)
}

/// Page storage (`localStorage`, drafts, language) of an isolated test instance (#1191): the
/// webview's data folder below the config folder (Windows, Linux) or a WebKit data store named after
/// it (macOS 14 and later).
#[cfg(feature = "test-access")]
fn isolated_storage<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
    config_dir: &std::path::Path,
) -> WebviewWindowBuilder<'a, R, M> {
    #[cfg(target_os = "macos")]
    {
        let _ = config_dir;
        builder.data_store_identifier(crate::test_access::data_store_id(config_dir))
    }
    #[cfg(not(target_os = "macos"))]
    builder.data_directory(config_dir.join("webview"))
}

/// Switches the native frame between the popover and the detached window (`window_mode::style`):
/// the popover's rounded material or clip, square content under the system frame in the window.
/// The page follows through `data-window` (tokens.css). Solid frames need nothing here. The test
/// build stays framed in both modes (`framed`).
pub fn apply_mode<R: Runtime>(window: &WebviewWindow<R>, detached: bool) {
    let framed = framed(detached);
    title_bar(window, framed);
    match current() {
        Frame::Vibrancy => {
            if window.set_effects(vibrancy_effects(framed)).is_err() {
                tracing::warn!("window material could not be switched");
            }
        }
        Frame::Rounded => round(window, clip_radius(framed)),
        Frame::Solid => return,
    }
    background(window, framed);
}

/// macOS draws the framed window's title bar transparent over the page (#617), which shows the
/// brand bar there; elsewhere the system title bar stays.
const OVERLAY_TITLE_BAR: bool = cfg!(target_os = "macos");
/// Screenshots of the showcase keep the system title bar, so cropping it leaves the page whole.
fn overlay_title_bar() -> bool {
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return false;
    }
    OVERLAY_TITLE_BAR
}

const TITLE_BAR_ON: &str = "document.documentElement.dataset.titlebar = \"overlay\";";
const TITLE_BAR_OFF: &str = "delete document.documentElement.dataset.titlebar;";

/// Switches the transparent title bar on for the framed window and off for the popover, and tells
/// the page through `data-titlebar`.
fn title_bar<R: Runtime>(window: &WebviewWindow<R>, framed: bool) {
    if !overlay_title_bar() {
        return;
    }
    after_frame_change(window, move |window| {
        if !overlay(window, framed) {
            tracing::warn!("title bar could not be switched");
            return;
        }
        window
            .eval(if framed { TITLE_BAR_ON } else { TITLE_BAR_OFF })
            .ok();
        // The buttons settle in the new title bar on the next pass of the run loop.
        let target = window.clone();
        after_frame_change(window, move |_| publish_buttons_end(&target));
    });
}

/// Last `--titlebar-buttons-end` handed to the page, as `f64` bits (`u64::MAX`: none yet).
#[cfg(target_os = "macos")]
static BUTTONS_END: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// Tells the page where the macOS window buttons end (`--titlebar-buttons-end`, tokens.css), so
/// the brand bar keeps a fixed gap after them, also in full screen where they leave the bar.
#[cfg(target_os = "macos")]
fn publish_buttons_end<R: Runtime>(window: &WebviewWindow<R>) {
    use std::sync::atomic::Ordering;
    let Some(end) = window
        .ns_window()
        .ok()
        .and_then(crate::frame_macos::window_buttons_end)
    else {
        return;
    };
    if BUTTONS_END.swap(end.to_bits(), Ordering::Relaxed) == end.to_bits() {
        return;
    }
    window.eval(buttons_end_script(end)).ok();
}

#[cfg(not(target_os = "macos"))]
const fn publish_buttons_end<R: Runtime>(_window: &WebviewWindow<R>) {}

/// Script that sets `--titlebar-buttons-end` on the page root.
#[cfg(any(target_os = "macos", test))]
fn buttons_end_script(end: f64) -> String {
    format!("document.documentElement.style.setProperty(\"--titlebar-buttons-end\", \"{end}px\");")
}

/// Runs `work` once a pending `set_decorations` has reached the window. Tauri hands that call to
/// the event loop, and tao then sets a fresh style mask from the main dispatch queue, which drops
/// the full-size content view of the overlay title bar. Switching right away left the detached
/// window with the system title bar strip above the page's brand bar and the window buttons out
/// of line with it (#337). Queued behind both, the overlay is the last word.
#[cfg(target_os = "macos")]
fn after_frame_change<R: Runtime>(
    window: &WebviewWindow<R>,
    work: impl FnOnce(&WebviewWindow<R>) + Send + 'static,
) {
    let target = window.clone();
    let queued = window.run_on_main_thread(move || {
        dispatch2::DispatchQueue::main().exec_async(move || work(&target));
    });
    if queued.is_err() {
        tracing::warn!("title bar switch could not be queued");
    }
}

#[cfg(not(target_os = "macos"))]
fn after_frame_change<R: Runtime>(
    window: &WebviewWindow<R>,
    work: impl FnOnce(&WebviewWindow<R>) + Send + 'static,
) {
    work(window);
}

#[cfg(target_os = "macos")]
fn overlay<R: Runtime>(window: &WebviewWindow<R>, on: bool) -> bool {
    window
        .ns_window()
        .is_ok_and(|handle| crate::frame_macos::overlay_title_bar(handle, on))
}

#[cfg(not(target_os = "macos"))]
const fn overlay<R: Runtime>(_window: &WebviewWindow<R>, _on: bool) -> bool {
    false
}

/// Window background behind the title bar of the detached window (`frame_macos`).
#[cfg(target_os = "macos")]
fn background<R: Runtime>(window: &WebviewWindow<R>, detached: bool) {
    let done = window
        .ns_window()
        .is_ok_and(|handle| crate::frame_macos::window_background(handle, detached));
    if !done {
        tracing::warn!("window background could not be switched");
    }
}

#[cfg(not(target_os = "macos"))]
const fn background<R: Runtime>(_window: &WebviewWindow<R>, _detached: bool) {}

/// Clips the opaque store window to `radius`; a failure leaves the square window.
#[cfg(target_os = "macos")]
fn round<R: Runtime>(window: &WebviewWindow<R>, radius: f64) {
    let rounded = window
        .ns_window()
        .is_ok_and(|handle| crate::frame_macos::round_corners(handle, radius));
    if !rounded {
        tracing::warn!("window corners could not be rounded, keeping the square frame");
    }
}

#[cfg(not(target_os = "macos"))]
const fn round<R: Runtime>(_window: &WebviewWindow<R>, _radius: f64) {}

/// Keeps the frame right after the user resized the window: the store build's shadow is derived
/// from the drawn pixels and must be recomputed for the new size. The layer clip and the vibrancy
/// material resize with their views on their own.
pub fn resized<R: Runtime>(window: &tauri::Window<R>) {
    if current() == Frame::Rounded {
        refresh_shadow(window);
    }
    // Entering or leaving full screen resizes the window and moves the window buttons.
    if overlay_title_bar()
        && let Some(webview) = window.get_webview_window(window.label())
    {
        publish_buttons_end(&webview);
    }
}

#[cfg(target_os = "macos")]
fn refresh_shadow<R: Runtime>(window: &tauri::Window<R>) {
    if let Ok(handle) = window.ns_window() {
        crate::frame_macos::refresh_shadow(handle);
    }
}

#[cfg(not(target_os = "macos"))]
const fn refresh_shadow<R: Runtime>(_window: &tauri::Window<R>) {}

/// Whether the popover keeps the window shadow: not over vibrancy (macOS derives it from the
/// square window, not the rounded material); the detached window always has one.
#[must_use]
pub const fn popover_shadow() -> bool {
    !matches!(current(), Frame::Vibrancy)
}

/// Frame of the running build.
const fn current() -> Frame {
    frame_for(Platform::current(), cfg!(feature = "store"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_learns_where_the_window_buttons_end() {
        assert_eq!(
            buttons_end_script(80.0),
            "document.documentElement.style.setProperty(\"--titlebar-buttons-end\", \"80px\");"
        );
    }

    #[test]
    fn only_the_direct_mac_build_gets_vibrancy_and_the_store_build_rounded_corners() {
        assert_eq!(frame_for(Platform::Mac, false), Frame::Vibrancy);
        assert_eq!(frame_for(Platform::Mac, true), Frame::Rounded);
        assert_eq!(frame_for(Platform::Windows, false), Frame::Solid);
        assert_eq!(frame_for(Platform::Windows, true), Frame::Solid);
        assert_eq!(frame_for(Platform::Other, false), Frame::Solid);
    }

    #[test]
    fn the_rounded_store_frame_keeps_the_solid_page() {
        assert_eq!(Frame::Rounded.attribute(), "solid");
        assert_eq!(Frame::Vibrancy.attribute(), "vibrancy");
    }

    #[test]
    fn vibrancy_prefers_liquid_glass_and_falls_back_to_the_popover_material() {
        let effects = vibrancy_effects(false);
        assert_eq!(
            effects.effects,
            vec![Effect::LiquidGlassRegular, Effect::Popover]
        );
        assert_eq!(effects.radius, Some(CORNER_RADIUS));
    }

    #[test]
    fn the_detached_window_gets_a_square_window_material_and_no_clip() {
        let effects = vibrancy_effects(true);
        assert_eq!(effects.effects, vec![Effect::UnderWindowBackground]);
        assert_eq!(effects.radius, None);
        assert_eq!(effects.state, Some(EffectState::FollowsWindowActiveState));
        assert!(clip_radius(true).abs() < f64::EPSILON);
        assert!((clip_radius(false) - CORNER_RADIUS).abs() < f64::EPSILON);
    }
}
