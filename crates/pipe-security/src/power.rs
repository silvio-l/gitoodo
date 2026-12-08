//! A power request that keeps the computer from idle sleep while the display may still turn off
//! (`PowerRequestSystemRequired`, never `PowerRequestDisplayRequired`, #2536). `powercfg
//! /requests` lists it under SYSTEM with the reason given here; it ends when the value is dropped
//! or the process ends.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
};
use windows::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows::core::PWSTR;

/// A set system-required power request; cleared and closed on drop.
#[derive(Debug)]
pub struct SystemRequired {
    /// The raw handle value (a `HANDLE` is no `Send`); owned, closed in `Drop`.
    handle: isize,
}

impl SystemRequired {
    /// Creates the request with `reason` (what `powercfg /requests` shows) and sets it.
    ///
    /// # Errors
    /// Windows refused to create or set the request.
    pub fn hold(reason: &str) -> std::io::Result<Self> {
        let mut wide: Vec<u16> = reason.encode_utf16().chain(std::iter::once(0)).collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: PWSTR(wide.as_mut_ptr()),
            },
        };
        #[expect(
            unsafe_code,
            reason = "creates a power request handle owned by SystemRequired"
        )]
        // SAFETY: `context` is a valid simple-string `REASON_CONTEXT` whose NUL-terminated string
        // `wide` outlives the call (Windows copies it); the returned handle is owned by `request`.
        let handle = unsafe { PowerCreateRequest(&raw const context) }.map_err(io_err)?;
        let request = Self {
            handle: handle.0 as isize,
        };
        #[expect(unsafe_code, reason = "sets the owned power request")]
        // SAFETY: `request.raw()` is the live power request handle created above.
        unsafe { PowerSetRequest(request.raw(), PowerRequestSystemRequired) }.map_err(io_err)?;
        Ok(request)
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.handle as *mut core::ffi::c_void)
    }
}

impl Drop for SystemRequired {
    fn drop(&mut self) {
        #[expect(unsafe_code, reason = "clears and closes the owned power request")]
        // SAFETY: the handle is the live power request this value owns; it is closed only here.
        unsafe {
            let _ = PowerClearRequest(self.raw(), PowerRequestSystemRequired);
            let _ = CloseHandle(self.raw());
        }
    }
}

fn io_err(error: windows::core::Error) -> std::io::Error {
    std::io::Error::other(error.message())
}
