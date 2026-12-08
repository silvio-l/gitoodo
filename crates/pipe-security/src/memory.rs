//! Physical memory query behind a safe interface.

use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Available physical memory in bytes, or `None` when the system query fails.
pub fn available_memory_bytes() -> Option<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?,
        ..MEMORYSTATUSEX::default()
    };
    #[expect(
        unsafe_code,
        reason = "system call writes into an initialized memory status buffer"
    )]
    // SAFETY: `status` is a live, correctly aligned MEMORYSTATUSEX with its size set.
    // The call only writes into this buffer and retains no pointer after returning.
    unsafe { GlobalMemoryStatusEx(&raw mut status) }.ok()?;
    Some(status.ullAvailPhys)
}
