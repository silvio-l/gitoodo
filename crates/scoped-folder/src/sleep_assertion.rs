//! A power assertion that keeps the Mac from sleeping on idle while the display may still turn
//! off (`PreventUserIdleSystemSleep`, #2536). It shows in `pmset -g assertions` under the name
//! given here and ends when the value is dropped or the process ends.

use std::ffi::{c_char, c_void};

type CFStringRef = *const c_void;
type IOPMAssertionID = u32;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;
const K_IO_RETURN_SUCCESS: i32 = 0;

#[link(name = "CoreFoundation", kind = "framework")]
#[expect(
    unsafe_code,
    reason = "CoreFoundation has no safe binding in this crate"
)]
unsafe extern "C" {
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const c_char,
        len: isize,
        encoding: u32,
        external: u8,
    ) -> CFStringRef;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "IOKit", kind = "framework")]
#[expect(unsafe_code, reason = "IOKit's power management has no safe binding")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        kind: CFStringRef,
        level: u32,
        name: CFStringRef,
        id: *mut IOPMAssertionID,
    ) -> i32;
    fn IOPMAssertionRelease(id: IOPMAssertionID) -> i32;
}

/// An owned `CFString`, released on drop.
struct CfString(CFStringRef);

impl CfString {
    fn new(text: &str) -> Option<Self> {
        let len = isize::try_from(text.len()).ok()?;
        // SAFETY: `text` is valid UTF-8 of `len` bytes for the whole call; CoreFoundation copies
        // the bytes (`external` is false) and returns an owned string or null.
        #[expect(unsafe_code, reason = "CoreFoundation call without a safe binding")]
        let string = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                text.as_ptr().cast(),
                len,
                K_CF_STRING_ENCODING_UTF8,
                0,
            )
        };
        (!string.is_null()).then_some(Self(string))
    }
}

impl Drop for CfString {
    fn drop(&mut self) {
        // SAFETY: the string was created by `CFStringCreateWithBytes` (owned, not null) and is
        // released exactly once.
        #[expect(unsafe_code, reason = "CoreFoundation call without a safe binding")]
        unsafe {
            CFRelease(self.0);
        }
    }
}

/// A held `PreventUserIdleSystemSleep` assertion; released on drop.
#[derive(Debug)]
pub struct SleepAssertion(IOPMAssertionID);

impl SleepAssertion {
    /// Creates the assertion under `name` (what `pmset -g assertions` shows).
    ///
    /// # Errors
    /// The strings could not be made or IOKit refused the assertion (its return code).
    pub fn prevent_idle_sleep(name: &str) -> Result<Self, String> {
        let kind = CfString::new("PreventUserIdleSystemSleep")
            .ok_or_else(|| "cannot create the assertion type".to_owned())?;
        let name =
            CfString::new(name).ok_or_else(|| "cannot create the assertion name".to_owned())?;
        let mut id: IOPMAssertionID = 0;
        // SAFETY: both strings are live `CFString`s for the whole call (IOKit retains what it
        // keeps), and `id` is a writable local the call fills.
        #[expect(unsafe_code, reason = "IOKit call without a safe binding")]
        let result = unsafe {
            IOPMAssertionCreateWithName(kind.0, K_IOPM_ASSERTION_LEVEL_ON, name.0, &raw mut id)
        };
        if result == K_IO_RETURN_SUCCESS {
            Ok(Self(id))
        } else {
            Err(format!("IOPMAssertionCreateWithName returned {result:#x}"))
        }
    }
}

impl Drop for SleepAssertion {
    fn drop(&mut self) {
        // SAFETY: the id came from a successful `IOPMAssertionCreateWithName` and is released
        // exactly once.
        #[expect(unsafe_code, reason = "IOKit call without a safe binding")]
        unsafe {
            IOPMAssertionRelease(self.0);
        }
    }
}
