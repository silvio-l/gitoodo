//! Build identity (#177): version, short and full commit (`-dirty`, `unknown`), build time and
//! variant, embedded by `build.rs` in every build. The status bar shows the version, the About
//! page everything; the start line of the log names the build, so a running preview can be
//! compared with the integration branch.

use serde::Serialize;
use tauri::{AppHandle, Runtime};

/// Short commit, `-dirty` for a modified work tree, `unknown` without Git metadata.
pub const COMMIT: &str = env!("GITOODO_COMMIT");
/// Full commit hash without the dirty mark, `unknown` without Git metadata.
pub const COMMIT_FULL: &str = env!("GITOODO_COMMIT_FULL");
/// Build time in UTC ISO-8601 (`SOURCE_DATE_EPOCH` when set); empty when unknown.
pub const BUILD_TIME: &str = env!("GITOODO_BUILD_TIME");
/// `direct` or `store` (feature `store`).
pub const VARIANT: &str = env!("GITOODO_BUILD_VARIANT");

/// What the About page and the status bar show. Never accounts, tokens or paths.
#[derive(Debug, Clone, Serialize)]
pub struct BuildIdentity {
    pub version: String,
    pub commit: &'static str,
    pub commit_full: &'static str,
    pub dirty: bool,
    /// `None` when the build did not record a time.
    pub built_at: Option<&'static str>,
    pub variant: &'static str,
    /// Test build with the `test-access` feature (never a release).
    pub test_access: bool,
    pub os: &'static str,
    pub arch: &'static str,
}

pub fn current<R: Runtime>(app: &AppHandle<R>) -> BuildIdentity {
    BuildIdentity {
        version: app.package_info().version.to_string(),
        commit: COMMIT,
        commit_full: COMMIT_FULL,
        dirty: COMMIT.ends_with("-dirty"),
        built_at: (!BUILD_TIME.is_empty()).then_some(BUILD_TIME),
        variant: VARIANT,
        test_access: cfg!(feature = "test-access"),
        os: crate::permissions::Platform::current().name(),
        arch: std::env::consts::ARCH,
    }
}

/// The app's log folder: the one the services share ([`gitoodo_core::paths::log_dir`]); the
/// test-access build keeps its own under its separate identifier, so it never writes into the
/// production logs, or the one `GITOODO_LOG_DIR`, `GITOODO_STATE_DIR` or its test profile names
/// (#1191).
///
/// # Errors
/// The folder cannot be determined.
pub fn log_dir<R: Runtime>(app: &AppHandle<R>) -> Result<std::path::PathBuf, String> {
    #[cfg(feature = "test-access")]
    {
        use tauri::Manager as _;
        app.path()
            .app_log_dir()
            .map(gitoodo_core::paths::test_access_log_dir)
            .map_err(|e| e.to_string())
    }
    #[cfg(not(feature = "test-access"))]
    {
        let _ = app;
        gitoodo_core::paths::log_dir().map_err(|e| e.to_string())
    }
}

/// Starts logging into the log folder shared with the services (a missing folder is not fatal)
/// and writes the start line, so support diagnostics name the exact build.
pub fn init_logging<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(log_dir) = log_dir(app) {
        gitoodo_core::logging::init(&log_dir, None);
    }
    let info = current(app);
    tracing::info!(
        event = "app_start",
        version = %info.version,
        commit = info.commit,
        built_at = info.built_at.unwrap_or("unknown"),
        variant = info.variant,
        "app started"
    );
}

#[tauri::command]
pub fn build_identity(app: AppHandle) -> BuildIdentity {
    current(&app)
}

/// Whether the running app has only an ad-hoc signature (a local or dev build): the keychain
/// then asks again after every new build (#364). Debug builds count as ad-hoc; elsewhere macOS
/// `codesign` tells. Blocking, runs a short child process once.
fn is_ad_hoc() -> bool {
    if cfg!(debug_assertions) {
        return true;
    }
    if !cfg!(target_os = "macos") {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    std::process::Command::new("codesign")
        .arg("-dv")
        .arg(exe)
        .output()
        .is_ok_and(|out| {
            // codesign prints its details to stderr.
            String::from_utf8_lossy(&out.stderr).contains("Signature=adhoc")
        })
}

#[tauri::command]
pub async fn ad_hoc_build() -> bool {
    static CACHE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if let Some(known) = CACHE.get() {
        return *known;
    }
    let found = tokio::task::spawn_blocking(is_ad_hoc)
        .await
        .unwrap_or(false);
    *CACHE.get_or_init(|| found)
}

/// What the feedback dialog may offer to attach (#213); shown as a preview first and sent only
/// when the user ticks it. Never tokens, hosts, accounts, paths or file contents: the log is an
/// allowlisted excerpt (`gitoodo_core::logging::excerpt`).
#[derive(Debug, Clone, Serialize)]
pub struct FeedbackDiagnostics {
    pub version: String,
    pub os: &'static str,
    pub arch: &'static str,
    pub channel: &'static str,
    pub log: Vec<String>,
}

#[tauri::command]
pub fn feedback_diagnostics(app: AppHandle) -> FeedbackDiagnostics {
    use gitoodo_core::logging::excerpt;
    gitoodo_core::logging::flush();
    let log = log_dir(&app)
        .map(|dir| excerpt::read_excerpt(&dir, excerpt::MAX_ENTRIES))
        .unwrap_or_default();
    FeedbackDiagnostics {
        version: app.package_info().version.to_string(),
        os: crate::permissions::Platform::current().name(),
        arch: std::env::consts::ARCH,
        channel: VARIANT,
        log,
    }
}

#[cfg(test)]
#[path = "../build_time.rs"]
mod build_time;

#[cfg(test)]
mod tests {
    use super::build_time::{iso_utc, stamp};
    use super::*;

    #[test]
    fn full_commit_matches_the_short_one() {
        let short = COMMIT.strip_suffix("-dirty").unwrap_or(COMMIT);
        assert!(
            COMMIT_FULL.starts_with(short) || short == "unknown",
            "{COMMIT_FULL} vs {COMMIT}"
        );
    }

    #[test]
    fn build_time_is_utc_iso_or_empty() {
        if BUILD_TIME.is_empty() {
            return;
        }
        let parsed =
            time::OffsetDateTime::parse(BUILD_TIME, &time::format_description::well_known::Rfc3339)
                .expect("build time is RFC 3339");
        assert_eq!(parsed.offset(), time::UtcOffset::UTC);
        assert!(BUILD_TIME.ends_with('Z'));
    }

    #[test]
    fn iso_utc_formats_fixed_times() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_794_822_067), "2026-11-16T09:41:07Z");
        assert_eq!(iso_utc(4_102_444_799), "2099-12-31T23:59:59Z");
    }

    #[test]
    fn source_date_epoch_wins_over_now() {
        assert_eq!(stamp(Some("1700000000"), Some(5)), Some(1_700_000_000));
        assert_eq!(stamp(Some(" 42\n"), Some(5)), Some(42));
        assert_eq!(stamp(Some(""), Some(5)), Some(5));
        assert_eq!(stamp(None, Some(5)), Some(5));
        assert_eq!(stamp(Some("yesterday"), Some(5)), None);
        assert_eq!(stamp(Some("-1"), Some(5)), None);
        assert_eq!(stamp(None, None), None);
    }

    #[test]
    fn variant_follows_the_store_feature() {
        assert_eq!(
            VARIANT,
            if cfg!(feature = "store") {
                "store"
            } else {
                "direct"
            }
        );
    }

    #[test]
    fn commit_is_a_short_hash_or_unknown() {
        let hash = COMMIT.strip_suffix("-dirty").unwrap_or(COMMIT);
        assert!(
            hash == "unknown" || (!hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit())),
            "unexpected commit {COMMIT}"
        );
    }
}
