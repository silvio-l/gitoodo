//! Standard error of a scheduled-task service (#749): Task Scheduler gives the process no
//! redirect, so without this its bootstrap errors and panics are lost.

use std::fs::File;
use std::io;
use std::os::windows::io::IntoRawHandle as _;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{STD_ERROR_HANDLE, SetStdHandle};

/// Points this process's standard error at `file` for the rest of its life. Rust's `stderr()`
/// and the panic output look the handle up on every write, so they follow at once. The handle is
/// handed to the process on purpose (never closed): standard error may be written until exit.
///
/// # Errors
/// Windows refused to set the handle; standard error stays as it was and `file` is closed.
pub fn redirect_stderr(file: File) -> io::Result<()> {
    let raw = file.into_raw_handle();
    #[expect(unsafe_code, reason = "Win32 call that takes over an owned handle")]
    // SAFETY: `raw` is a valid, open file handle this process owns; after a successful call the
    // process keeps it as its standard error handle and it is never closed here.
    let set = unsafe { SetStdHandle(STD_ERROR_HANDLE, HANDLE(raw)) };
    if let Err(err) = set {
        #[expect(unsafe_code, reason = "taking the handle back to close it")]
        // SAFETY: the call failed, so the handle is still only ours; it is closed exactly once.
        drop(unsafe { <File as std::os::windows::io::FromRawHandle>::from_raw_handle(raw) });
        return Err(io::Error::other(err));
    }
    Ok(())
}
