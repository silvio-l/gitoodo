//! Whether this app start came from start at sign-in, so the regular window may stay hidden when
//! the user chose "only the tray icon at login" (`docs/window-frame.md`, "Window and tray").
//!
//! The autostart plugin's entries (Windows setup install, Linux, macOS outside an app bundle) start
//! the app with [`AUTOSTART_ARG`]. The macOS login item (`SMAppService`) passes no arguments; the
//! system marks its launch in the "open application" Apple event instead
//! (`keyAELaunchedAsLogInItem`). The MSIX startup task passes neither, so such a start counts as
//! a start by hand and shows the window.

/// Argument the autostart plugin's entries pass.
pub const AUTOSTART_ARG: &str = "--autostart";

/// Whether the app was started at sign-in. Read once, early in the start-up (the Apple event is
/// only current while the launch is being handled).
pub fn detect() -> bool {
    has_flag(std::env::args()) || login_item_launch()
}

fn has_flag(mut args: impl Iterator<Item = String>) -> bool {
    args.any(|arg| arg == AUTOSTART_ARG)
}

/// A four-character Apple event code.
const fn code(text: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*text)
}

/// `kCoreEventClass`, `kAEOpenApplication`, `keyAEPropData`, `keyAELaunchedAsLogInItem`.
const CORE_EVENT_CLASS: u32 = code(b"aevt");
const OPEN_APPLICATION: u32 = code(b"oapp");
#[cfg(target_os = "macos")]
const PROP_DATA: u32 = code(b"prdt");
const LAUNCHED_AS_LOGIN_ITEM: u32 = code(b"lgit");

/// The "open application" event marked as a login item launch.
const fn is_login_open(class: u32, id: u32, prop: Option<u32>) -> bool {
    class == CORE_EVENT_CLASS
        && id == OPEN_APPLICATION
        && matches!(prop, Some(value) if value == LAUNCHED_AS_LOGIN_ITEM)
}

#[cfg(target_os = "macos")]
fn login_item_launch() -> bool {
    use objc2_foundation::NSAppleEventManager;
    let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else {
        return false;
    };
    let prop = event
        .paramDescriptorForKeyword(PROP_DATA)
        .map(|value| value.enumCodeValue());
    is_login_open(event.eventClass(), event.eventID(), prop)
}

#[cfg(not(target_os = "macos"))]
const fn login_item_launch() -> bool {
    let _ = is_login_open;
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plugin_entry_marks_its_start() {
        let args = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(has_flag(args(&["gitoodo", "--autostart"]).into_iter()));
        assert!(!has_flag(args(&["gitoodo"]).into_iter()));
        assert!(!has_flag(args(&["gitoodo", "--autostart=no"]).into_iter()));
    }

    #[test]
    fn only_the_login_items_open_event_counts() {
        assert!(is_login_open(
            code(b"aevt"),
            code(b"oapp"),
            Some(code(b"lgit"))
        ));
        assert!(!is_login_open(code(b"aevt"), code(b"oapp"), None));
        assert!(!is_login_open(
            code(b"aevt"),
            code(b"rapp"),
            Some(code(b"lgit"))
        ));
        assert_eq!(code(b"aevt"), 0x6165_7674);
    }
}
