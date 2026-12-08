//! Rounded corners for the opaque popover window of the Mac App Store build, with public AppKit
//! and Core Animation API only (`docs/window-frame.md`, "Store build").
//!
//! The window's content view gets a layer whose `cornerRadius` and `masksToBounds` clip the
//! webview; the window itself turns non-opaque with a clear background so only the clipped corners
//! are see-through. The webview keeps drawing its own opaque background, so WebKit's private
//! `drawsBackground` key is never needed. macOS derives the shadow of a non-opaque window from its
//! drawn pixels, so the shadow follows the rounded shape once it is recomputed.

use std::ffi::c_void;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSColor, NSToolbar, NSWindow, NSWindowButton, NSWindowStyleMask,
    NSWindowTitleVisibility, NSWindowToolbarStyle,
};
use objc2_foundation::NSString;

/// Value of `kCALayerCornerCurveContinuous` (the squircle curve Liquid Glass and system windows
/// use). Built from its documented string value: reading the extern static would need `unsafe`.
const CORNER_CURVE_CONTINUOUS: &str = "continuous";

/// The app's `NSWindow` behind Tauri's raw handle, found among `NSApp.windows` by identity, so no
/// pointer is ever dereferenced here.
fn app_window(mtm: MainThreadMarker, handle: *mut c_void) -> Option<Retained<NSWindow>> {
    NSApplication::sharedApplication(mtm)
        .windows()
        .iter()
        .find(|window| Retained::as_ptr(window).cast::<c_void>().cast_mut() == handle)
}

/// Clips the window identified by `handle` (Tauri's `ns_window()`) to `radius` points. Must run on
/// the main thread; returns `false` when it could not (the window then stays square and opaque).
pub fn round_corners(handle: *mut c_void, radius: f64) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(window) = app_window(mtm, handle) else {
        return false;
    };
    let Some(content) = window.contentView() else {
        return false;
    };
    content.setWantsLayer(true);
    let Some(layer) = content.layer() else {
        return false;
    };
    layer.setCornerRadius(radius);
    layer.setCornerCurve(&NSString::from_str(CORNER_CURVE_CONTINUOUS));
    layer.setMasksToBounds(true);
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(true);
    window.invalidateShadow();
    true
}

/// Recomputes the shadow of the window behind `handle` after a resize, so it keeps following the
/// rounded corners at the new size. Main thread only; does nothing when the window is not found.
pub fn refresh_shadow(handle: *mut c_void) {
    if let Some(window) = MainThreadMarker::new().and_then(|mtm| app_window(mtm, handle)) {
        window.invalidateShadow();
    }
}

/// Where the window buttons (close, minimise, zoom) of the window behind `handle` end, in points
/// from the window's left edge, so the page's brand bar keeps clear of them (#741). `0` while the
/// buttons are not in the bar: full screen (they slide in with the menu bar) or a window without
/// them, and when a right-to-left system puts them on the right. Main thread only; `None` when the
/// window is not found.
pub fn window_buttons_end(handle: *mut c_void) -> Option<f64> {
    let window = MainThreadMarker::new().and_then(|mtm| app_window(mtm, handle))?;
    let mask = window.styleMask();
    if mask.contains(NSWindowStyleMask::FullScreen) || !mask.contains(NSWindowStyleMask::Titled) {
        return Some(0.0);
    }
    let Some(zoom) = window.standardWindowButton(NSWindowButton::ZoomButton) else {
        return Some(0.0);
    };
    if zoom.isHiddenOrHasHiddenAncestor() {
        return Some(0.0);
    }
    let frame = zoom.convertRect_toView(zoom.bounds(), None);
    if frame.origin.x > window.frame().size.width / 2.0 {
        return Some(0.0);
    }
    Some((frame.origin.x + frame.size.width).ceil())
}

/// Background of the window behind `handle` around and behind the page: the system window
/// background in the detached window, so its title bar is drawn like any app window's instead of
/// showing through the transparent window; clear again for the popover, whose rounded material
/// or clip is the only visible shape. Main thread only; `false` when the window is not found.
pub fn window_background(handle: *mut c_void, detached: bool) -> bool {
    let Some(window) = MainThreadMarker::new().and_then(|mtm| app_window(mtm, handle)) else {
        return false;
    };
    let color = if detached {
        NSColor::windowBackgroundColor()
    } else {
        NSColor::clearColor()
    };
    window.setBackgroundColor(Some(&color));
    window.invalidateShadow();
    true
}

/// Title bar of the framed window behind `handle` (#617): transparent and without its title, the
/// page reaching up beneath it, so the page draws the brand bar next to the window buttons. Off
/// again for the borderless popover. An empty unified toolbar makes the bar as tall as the page's
/// brand bar (`--titlebar-height`, tokens.css), so the window buttons sit centred in it. Main
/// thread only; `false` when the window is not found.
pub fn overlay_title_bar(handle: *mut c_void, on: bool) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(window) = app_window(mtm, handle) else {
        return false;
    };
    let mut mask = window.styleMask();
    if on && mask.contains(NSWindowStyleMask::Titled) {
        mask.insert(NSWindowStyleMask::FullSizeContentView);
    } else {
        mask.remove(NSWindowStyleMask::FullSizeContentView);
    }
    window.setStyleMask(mask);
    window.setTitlebarAppearsTransparent(on);
    window.setTitleVisibility(if on {
        NSWindowTitleVisibility::Hidden
    } else {
        NSWindowTitleVisibility::Visible
    });
    if on {
        if window.toolbar().is_none() {
            window.setToolbar(Some(&NSToolbar::new(mtm)));
        }
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
    } else {
        window.setToolbar(None);
    }
    true
}
