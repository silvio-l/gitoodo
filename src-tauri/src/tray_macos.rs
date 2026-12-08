//! macOS attention tray icon: the normal glyph in the menu bar's own black or white, only the
//! check red, outlined in that black or white.
//!
//! A template image cannot carry colour and a fixed bitmap cannot follow the menu bar, so the icon
//! is an `NSImage` with a drawing handler. AppKit calls it with the status bar button's appearance
//! as the current drawing appearance (also again after a light/dark or wallpaper change), and it
//! draws the body and check layers for that appearance. All layers share the frame of the template
//! image (`scripts/brand.py --tray`), so nothing moves when the state changes. The
//! outline keeps the red marker visible on wallpaper-tinted bars (#1383, `tray_layers`).

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSAppearance, NSCompositingOperation, NSImage, NSStatusItem};
use objc2_foundation::{NSArray, NSData, NSRect, NSSize, NSString};

use crate::tray_layers::{BODY_DARK, BODY_LIGHT, CHECK_DARK, CHECK_LIGHT};

/// Image height `tray-icon` gives every status item icon, in points (template icon included).
const ICON_HEIGHT_PT: f64 = 18.0;

fn layer(png: &[u8]) -> Option<Retained<NSImage>> {
    NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png))
}

/// Values of `NSAppearanceNameAqua` / `NSAppearanceNameDarkAqua`. Built from their documented
/// string values: reading AppKit's extern statics would need `unsafe`.
const AQUA: &str = "NSAppearanceNameAqua";
const DARK_AQUA: &str = "NSAppearanceNameDarkAqua";

/// Whether AppKit is currently drawing for a dark appearance (dark or vibrant dark menu bar,
/// high-contrast variants included: they match the closest of the two names).
fn drawing_dark() -> bool {
    let names =
        NSArray::from_retained_slice(&[NSString::from_str(AQUA), NSString::from_str(DARK_AQUA)]);
    NSAppearance::currentDrawingAppearance()
        .bestMatchFromAppearancesWithNames(&names)
        .is_some_and(|name| name.to_string() == DARK_AQUA)
}

/// The attention icon, `None` when a layer cannot be decoded; `paused` dims it for halted
/// automation (#1333).
fn attention_image(paused: bool) -> Option<Retained<NSImage>> {
    let opacity = if paused {
        f64::from(crate::tray::PAUSED_OPACITY_PERCENT) / 100.0
    } else {
        1.0
    };
    let light = layer(BODY_LIGHT)?;
    let dark = layer(BODY_DARK)?;
    let check_light = layer(CHECK_LIGHT)?;
    let check_dark = layer(CHECK_DARK)?;
    let px = light.size();
    let size = NSSize::new(px.width / px.height * ICON_HEIGHT_PT, ICON_HEIGHT_PT);
    let draw = move |image: &NSImage, rect: NSRect| {
        image.drawInRect_fromRect_operation_fraction(
            rect,
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            opacity,
        );
    };
    let handler = RcBlock::new(move |rect: NSRect| {
        let (body, check) = if drawing_dark() {
            (&dark, &check_dark)
        } else {
            (&light, &check_light)
        };
        draw(body, rect);
        draw(check, rect);
        Bool::YES
    });
    Some(NSImage::imageWithSize_flipped_drawingHandler(
        size, false, &handler,
    ))
}

/// Puts the attention icon on the status item's button, dimmed while automation is halted. Must
/// run on the main thread; returns `false` when it could not (the caller then keeps the plain icon).
pub fn show_attention(item: &NSStatusItem, paused: bool) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let (Some(button), Some(image)) = (item.button(mtm), attention_image(paused)) else {
        return false;
    };
    button.setImage(Some(&image));
    true
}

/// Sets the accessibility label of the status item's button (#1379): AppKit otherwise reports the
/// count as name and "status menu" as description, so assistive technology and voice control
/// never learn the app's name. Must run on the main thread; `false` when it could not.
pub fn set_accessibility_label(item: &NSStatusItem, label: &str) -> bool {
    use objc2_app_kit::NSAccessibility;
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(button) = item.button(mtm) else {
        return false;
    };
    button.setAccessibilityLabel(Some(&NSString::from_str(label)));
    true
}

/// Makes a press of the status item's button without the mouse (Control-F8 or Full Keyboard
/// Access, then Return or Space; VoiceOver and Voice Control) call `handler` (#1384): the tray
/// library leaves the button without an action, so such a press did nothing. Mouse clicks keep
/// their own handling. Must run on the main thread; `false` when it could not.
pub fn on_keyboard_press(item: &NSStatusItem, handler: Box<dyn Fn()>) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(button) = item.button(mtm) else {
        return false;
    };
    gitoodo_scoped_folder::on_press(&button, handler);
    true
}
