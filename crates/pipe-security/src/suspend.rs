//! Pausing and resuming processes (#970) behind a safe interface: every thread of each given
//! process is suspended or resumed, as the system's own debugger does. A process that is gone
//! is skipped.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{
    OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
};

/// Suspends (`pause`) or resumes every thread of the processes `pids`. Returns the number of
/// threads changed; 0 when the system lists no thread of them.
#[must_use]
pub fn suspend_processes(pids: &[u32], pause: bool) -> u32 {
    #[expect(
        unsafe_code,
        reason = "system call takes a snapshot handle that is closed below"
    )]
    // SAFETY: plain flags; the returned handle is owned here and closed before returning.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return 0;
    };
    let mut entry = THREADENTRY32 {
        dwSize: u32::try_from(std::mem::size_of::<THREADENTRY32>()).unwrap_or(0),
        ..THREADENTRY32::default()
    };
    let mut changed = 0;
    #[expect(
        unsafe_code,
        reason = "system call writes the first entry into an initialized buffer"
    )]
    // SAFETY: `snapshot` is a live snapshot handle and `entry` a live THREADENTRY32 with its
    // size set; the call keeps no pointer after returning.
    let mut more = unsafe { Thread32First(snapshot, &raw mut entry) }.is_ok();
    while more {
        if pids.contains(&entry.th32OwnerProcessID) {
            #[expect(
                unsafe_code,
                reason = "opens a thread handle that is closed right after use"
            )]
            // SAFETY: plain arguments; the handle is owned here and closed after the call.
            if let Ok(thread) =
                unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) }
            {
                #[expect(
                    unsafe_code,
                    reason = "suspends or resumes a live thread handle and closes it"
                )]
                // SAFETY: `thread` is a live handle with suspend/resume access, closed once.
                let previous = unsafe {
                    let previous = if pause {
                        SuspendThread(thread)
                    } else {
                        ResumeThread(thread)
                    };
                    let _ = CloseHandle(thread);
                    previous
                };
                if previous != u32::MAX {
                    changed += 1;
                }
            }
        }
        #[expect(
            unsafe_code,
            reason = "system call writes the next entry into an initialized buffer"
        )]
        // SAFETY: as for `Thread32First`.
        {
            more = unsafe { Thread32Next(snapshot, &raw mut entry) }.is_ok();
        }
    }
    #[expect(unsafe_code, reason = "closes the snapshot handle taken above")]
    // SAFETY: `snapshot` is live and closed exactly once.
    let _ = unsafe { CloseHandle(snapshot) };
    changed
}
