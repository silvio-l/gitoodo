//! UI automation switch (issue #235): lets a worker drive the installed, signed store build with
//! computer-use tooling, without a special build.
//!
//! Off unless the app is started with `GITOODO_UI_AUTOMATION=1` in its environment
//! (`open -n --env GITOODO_UI_AUTOMATION=1 /Applications/Gitoodo.app`). Nobody sets that by
//! accident, so end users see no change and get no extra permission prompt. When on, the app
//! is a regular (Dock) app so the accessibility API lists it, the popover opens at start and
//! stays open on blur, and the webview mirrors every `data-testid` into the accessibility tree.
//! Everything else (popover frame, placement, account, keychain) is the normal build.
//! How to use it: `docs/test-access.md`.

/// Environment variable that switches the automation mode on.
pub const ENV: &str = "GITOODO_UI_AUTOMATION";

/// Whether the automation mode is on (always in the test access build).
pub fn enabled() -> bool {
    cfg!(feature = "test-access") || std::env::var_os(ENV).is_some_and(|value| value == "1")
}

/// Environment variable that keeps the page's own roles in the accessibility tree (#1163).
pub const REAL_ROLES_ENV: &str = "GITOODO_TEST_REAL_ROLES";

/// Whether the webview mirrors test ids into the accessibility tree. The mirror writes each test
/// id into `aria-roledescription`, which a screen reader speaks in place of the role ("shell-
/// settings" instead of "button"); a screen-reader pass sets `GITOODO_TEST_REAL_ROLES=1` to hear
/// the roles a user hears, and finds controls by their names instead of their test ids.
pub fn mirrors_test_ids() -> bool {
    enabled() && std::env::var_os(REAL_ROLES_ENV).is_none_or(|value| value != "1")
}
