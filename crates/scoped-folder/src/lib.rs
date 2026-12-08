//! Security-scoped bookmarks for the sandboxed Mac App Store build: remember a folder the user
//! picked in the open panel, and get access to it again in a later launch without asking.
//!
//! Bookmark bytes are an opaque blob without secrets; the caller stores them wherever it keeps
//! its state. It also declares the delegate that reports a click on a notification
//! ([`notification_clicks`], #939) and reads the notification permission without a prompt
//! ([`authorization`], #1215), and gives the menu bar button an action for presses without the
//! mouse ([`on_press`], #1384), and holds the power assertion that keeps a worker computer awake
//! ([`SleepAssertion`], #2536). Elsewhere only the Windows rating request lives here.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod notification;
#[cfg(target_os = "macos")]
mod press;
/// APFS private size of a file, for the disk cleanup's honest accounting.
#[cfg(target_os = "macos")]
pub mod private_size;
/// The power assertion that keeps a worker computer from idle sleep (#2536).
#[cfg(target_os = "macos")]
mod sleep_assertion;

#[cfg(target_os = "macos")]
pub use mac::{Access, Error, Resolved, create, resolve};
#[cfg(target_os = "macos")]
pub use notification::{Authorization, ClickHandler, authorization, notification_clicks};
#[cfg(target_os = "macos")]
pub use press::{PressHandler, on_press};
#[cfg(target_os = "macos")]
pub use sleep_assertion::SleepAssertion;

/// Asks the system for the native rating dialog (`SKStoreReviewController`, #76).
#[cfg(target_os = "macos")]
pub mod review {
    /// Calls `requestReview`; the system decides whether anything is shown (it throttles on its
    /// own). Nothing comes back: whether the dialog appeared or a review was submitted cannot be
    /// measured. Call it from the main thread.
    pub fn request() {
        // SAFETY: `requestReview` is a class method without arguments or preconditions; the
        // binding only marks it `unsafe` because it is not annotated for safety.
        #[expect(
            unsafe_code,
            deprecated,
            reason = "StoreKit binding marks the call unsafe"
        )]
        unsafe {
            objc2_store_kit::SKStoreReviewController::requestReview();
        }
    }
}

/// Asks the Microsoft Store for the native rating dialog (`StoreContext`, #76, #712).
///
/// Written for the MSIX build and only compile-checked on the development machines: it needs
/// package identity, so it cannot be run outside a packaged app.
#[cfg(windows)]
pub mod review {
    use windows::Services::Store::{StoreContext, StoreRateAndReviewStatus};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::IInitializeWithWindow;
    use windows::core::Interface as _;

    /// What the store reported for one request.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Outcome {
        /// `Succeeded`, `CanceledByUser`, `NetworkError`, `Error` or `Other`.
        pub status: &'static str,
        /// `WasUpdated` (`UpdatedExistingRatingOrReview` in Microsoft's documentation): the
        /// customer changed an earlier rating or review instead of writing a new one.
        pub updated_existing: bool,
    }

    /// Starts the rate-and-review dialog owned by the window `hwnd` and returns at once; `done`
    /// runs with the store's answer when the dialog closes (on a thread of the store's choice).
    /// Microsoft: the request "must be called on the UI thread", so call this from the app's
    /// main thread; it never blocks it.
    ///
    /// # Errors
    /// The store context is unavailable (no package identity) or the request could not start;
    /// `done` is then not called.
    pub fn request<F>(hwnd: isize, done: F) -> Result<(), String>
    where
        F: FnOnce(Result<Outcome, String>) + Send + 'static,
    {
        let context =
            StoreContext::GetDefault().map_err(|e| format!("no store context ({})", e.code()))?;
        // A desktop app must hand the store a window to parent its dialog on.
        let init: IInitializeWithWindow = context
            .cast()
            .map_err(|e| format!("no window interop ({})", e.code()))?;
        // SAFETY: `Initialize` only stores the window handle; it comes from the app's own main
        // window and the store validates it before use.
        #[expect(unsafe_code, reason = "COM method of the window interop interface")]
        unsafe { init.Initialize(HWND(hwnd as *mut core::ffi::c_void)) }
            .map_err(|e| format!("window interop failed ({})", e.code()))?;
        let operation = context
            .RequestRateAndReviewAppAsync()
            .map_err(|e| format!("rating request failed ({})", e.code()))?;
        // A completion handler instead of `join`: the UI thread keeps running the dialog.
        operation
            .when(move |result| {
                done(
                    result
                        .map_err(|e| format!("rating request failed ({})", e.code()))
                        .and_then(|result| {
                            let status = result
                                .Status()
                                .map_err(|e| format!("rating status unreadable ({})", e.code()))?;
                            let status = match status {
                                StoreRateAndReviewStatus::Succeeded => "Succeeded",
                                StoreRateAndReviewStatus::CanceledByUser => "CanceledByUser",
                                StoreRateAndReviewStatus::NetworkError => "NetworkError",
                                StoreRateAndReviewStatus::Error => "Error",
                                _ => "Other",
                            };
                            Ok(Outcome {
                                status,
                                updated_existing: result.WasUpdated().unwrap_or(false),
                            })
                        }),
                );
            })
            .map_err(|e| format!("rating handler failed ({})", e.code()))
    }
}

/// Where the running app was installed from (#712).
pub mod install {
    /// macOS: whether `path` (the bundle's `Contents/_MASReceipt/receipt`) is a file.
    #[must_use]
    pub fn file_exists(path: &std::path::Path) -> bool {
        path.is_file()
    }

    /// Windows: the package full name of the running process, `None` without package identity
    /// (`GetCurrentPackageFullName` then reports `APPMODEL_ERROR_NO_PACKAGE`).
    #[cfg(windows)]
    #[must_use]
    pub fn package_full_name() -> Option<String> {
        use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
        use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
        use windows::core::PWSTR;

        let mut len: u32 = 0;
        // SAFETY: a null buffer with length 0 only asks for the needed length.
        #[expect(unsafe_code, reason = "Win32 call without a safe binding")]
        let first = unsafe { GetCurrentPackageFullName(&raw mut len, None) };
        if first != ERROR_INSUFFICIENT_BUFFER || len == 0 || len > 1024 {
            return None;
        }
        let mut buf = vec![0_u16; len as usize];
        // SAFETY: `buf` holds `len` UTF-16 units, as the first call asked for.
        #[expect(unsafe_code, reason = "Win32 call without a safe binding")]
        let second =
            unsafe { GetCurrentPackageFullName(&raw mut len, Some(PWSTR(buf.as_mut_ptr()))) };
        if second != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16(&buf[..end]).ok()
    }

    /// Other systems have no store package.
    #[cfg(not(windows))]
    #[must_use]
    pub fn package_full_name() -> Option<String> {
        None
    }
}
