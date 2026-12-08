//! Whether this process runs with MSIX package identity. The Microsoft Store build always does;
//! the direct build does when it was installed from the release's MSIX instead of the per-user
//! setup (docs/release.md, "Windows: MSIX and setup"). A packaged process starts at sign-in through
//! the manifest's startup task and posts notifications under its package identity; the setup
//! install keeps the autostart plugin (`Run` key) and the notification plugin.

/// True when the process has package identity (Windows only; asked once, then cached).
#[cfg(windows)]
pub fn is_packaged() -> bool {
    static PACKAGED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PACKAGED.get_or_init(|| windows::ApplicationModel::Package::Current().is_ok())
}
