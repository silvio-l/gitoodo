//! A start-up that fails before the window works (a store from a newer Gitoodo, an unreadable
//! config folder, a window that cannot be created) no longer quits silently: the cause goes to
//! the log once, then a native error dialog says what happened, what to do and where the log is.
//! English like every Rust-side text before the frontend pushes its catalogue (`texts`); there is
//! no frontend yet at this point.

use gitoodo_core::logging::redact::scrub;
use gitoodo_core::store::StoreError;
use std::error::Error;
use std::path::Path;

/// Where the newest release is offered (site, "Download").
const DOWNLOAD_URL: &str = "https://gitoodo.com/#download";

/// The schema versions of a store a newer Gitoodo wrote, from anywhere in the error's chain.
fn newer_data(err: &(dyn Error + 'static)) -> Option<(u64, u64)> {
    let mut next = Some(err);
    while let Some(current) = next {
        if let Some(StoreError::UnsupportedVersion { found, supported }) =
            current.downcast_ref::<StoreError>()
        {
            return Some((*found, *supported));
        }
        next = current.source();
    }
    None
}

/// The dialog's text: what happened, what to do, where the log lies. Secrets are scrubbed.
fn message(err: &(dyn Error + 'static), version: &str, log_dir: Option<&Path>) -> String {
    let what = match newer_data(err) {
        Some((found, supported)) => format!(
            "This Gitoodo ({version}) is older than your data: a newer Gitoodo saved it in format \
             {found}, this version reads up to format {supported}.\n\nInstall the newest Gitoodo \
             ({DOWNLOAD_URL}) or the newer version you used before. Your data was left unchanged."
        ),
        None => format!(
            "Gitoodo {version} stopped while starting: {}",
            scrub(&err.to_string())
        ),
    };
    match log_dir {
        Some(dir) => format!("{what}\n\nDetails are in the log in {}", dir.display()),
        None => what,
    }
}

/// Logs the failure and, outside automation runs (nobody there to close a modal), shows it.
pub fn report(app: &tauri::AppHandle, err: &(dyn Error + 'static)) {
    tracing::error!(
        event = "startup_failed",
        error = %scrub(&err.to_string()),
        "start-up failed"
    );
    gitoodo_core::logging::flush();
    if crate::automation::enabled() {
        return;
    }
    let version = app.package_info().version.to_string();
    let log_dir = crate::build_identity::log_dir(app).ok();
    show(&message(err, &version, log_dir.as_deref()));
}

/// A blocking native alert on the main thread (setup runs there, before the event loop).
#[cfg(any(target_os = "macos", windows))]
fn show(text: &str) {
    const TITLE: &str = "Gitoodo cannot start";
    // A menu-bar app is in the background; without this the alert can open behind other windows.
    #[cfg(target_os = "macos")]
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Regular);
        app.activate();
    }
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(TITLE)
        .set_description(text)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(not(any(target_os = "macos", windows)))]
fn show(_text: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("loading the settings failed")]
    struct Wrapped(#[source] StoreError);

    #[test]
    fn newer_data_names_both_formats_what_to_do_and_the_log() {
        let err: Box<dyn Error> = Box::new(StoreError::UnsupportedVersion {
            found: 7,
            supported: 4,
        });
        let text = message(err.as_ref(), "1.2.3", Some(Path::new("/logs")));
        assert!(text.contains("This Gitoodo (1.2.3) is older than your data"));
        assert!(text.contains("format 7"));
        assert!(text.contains("up to format 4"));
        assert!(text.contains(DOWNLOAD_URL));
        assert!(text.contains("left unchanged"));
        assert!(text.ends_with("Details are in the log in /logs"));
    }

    #[test]
    fn newer_data_is_found_below_a_wrapper() {
        let err: Box<dyn Error> = Box::new(Wrapped(StoreError::UnsupportedVersion {
            found: 2,
            supported: 1,
        }));
        assert_eq!(newer_data(err.as_ref()), Some((2, 1)));
    }

    #[test]
    fn other_failures_show_their_cause_without_secrets() {
        let err: Box<dyn Error> =
            "config dir unreadable (Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456)".into();
        let text = message(err.as_ref(), "1.2.3", None);
        assert!(text.starts_with("Gitoodo 1.2.3 stopped while starting: config dir unreadable"));
        assert!(!text.contains("abcdefghijklmnopqrstuvwxyz123456"));
        assert!(!text.contains("Details are in the log"));
    }
}
