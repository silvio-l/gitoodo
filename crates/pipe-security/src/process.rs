//! Watching the app that started this process (#600, #1331) behind a safe interface: the
//! parent process id from a process snapshot, and a held handle on the app's process that tells
//! whether it still runs. Windows does not re-parent an orphan, so the child asks the app's
//! process itself instead of comparing parent ids as on Unix.

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// The process id that started this process, from a process snapshot; `None` when the system
/// lists no entry for it. The id stays the same after the parent ends (no re-parenting).
#[must_use]
pub fn parent_process_id() -> Option<u32> {
    let own = std::process::id();
    #[expect(
        unsafe_code,
        reason = "system call takes a snapshot handle that is closed below"
    )]
    // SAFETY: plain flags; the returned handle is owned here and closed before returning.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..PROCESSENTRY32W::default()
    };
    let mut parent = None;
    #[expect(
        unsafe_code,
        reason = "system call writes the first entry into an initialized buffer"
    )]
    // SAFETY: `snapshot` is a live snapshot handle and `entry` a live PROCESSENTRY32W with its
    // size set; the call keeps no pointer after returning.
    let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) }.is_ok();
    while more {
        if entry.th32ProcessID == own {
            parent = Some(entry.th32ParentProcessID);
            break;
        }
        #[expect(
            unsafe_code,
            reason = "system call writes the next entry into an initialized buffer"
        )]
        // SAFETY: as for `Process32FirstW`.
        {
            more = unsafe { Process32NextW(snapshot, &raw mut entry) }.is_ok();
        }
    }
    #[expect(unsafe_code, reason = "closes the snapshot handle taken above")]
    // SAFETY: `snapshot` is live and closed exactly once.
    let _ = unsafe { CloseHandle(snapshot) };
    parent
}

/// A held handle on another process: while it is open the system keeps that process's id from
/// being reused, so [`ProcessWatch::is_alive`] always asks about the same process.
#[derive(Debug)]
pub struct ProcessWatch {
    /// The raw handle value (a `HANDLE` is no `Send`); owned, closed in `Drop`.
    handle: isize,
}

impl ProcessWatch {
    /// Opens the process `pid` for waiting, but only when it started before this process: a
    /// younger process with that id took it over after the app had ended (id reuse) and is no
    /// app this process should follow. `None` when the process is gone or cannot be opened.
    #[must_use]
    pub fn open_older(pid: u32) -> Option<Self> {
        #[expect(
            unsafe_code,
            reason = "opens a process handle that the returned value owns and closes"
        )]
        // SAFETY: plain arguments; the handle is owned by the returned value (or closed below).
        let handle = unsafe {
            OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
        }
        .ok()?;
        let watch = Self {
            handle: handle.0 as isize,
        };
        #[expect(unsafe_code, reason = "reads the pseudo handle of this process")]
        // SAFETY: no arguments; the pseudo handle needs no closing.
        let own = unsafe { GetCurrentProcess() };
        match (created_at(watch.raw()), created_at(own)) {
            (Some(theirs), Some(ours)) if theirs > ours => None,
            _ => Some(watch),
        }
    }

    /// Whether the watched process still runs (its handle is not signalled yet).
    #[must_use]
    pub fn is_alive(&self) -> bool {
        #[expect(unsafe_code, reason = "polls a live process handle without waiting")]
        // SAFETY: the handle is owned by `self` and open until `Drop`.
        let state = unsafe { WaitForSingleObject(self.raw(), 0) };
        state == WAIT_TIMEOUT
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.handle as *mut core::ffi::c_void)
    }
}

impl Drop for ProcessWatch {
    fn drop(&mut self) {
        #[expect(unsafe_code, reason = "closes the process handle owned by this value")]
        // SAFETY: the handle came from `OpenProcess` and is closed exactly once.
        let _ = unsafe { CloseHandle(self.raw()) };
    }
}

/// The creation time of a process as 100 ns ticks, or `None` when the system refuses it.
fn created_at(process: HANDLE) -> Option<u64> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    #[expect(
        unsafe_code,
        reason = "system call writes four times into initialized buffers"
    )]
    // SAFETY: `process` is a live handle with query access; the buffers are live and the call
    // keeps no pointer after returning.
    unsafe {
        GetProcessTimes(
            process,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .ok()?;
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_runner_is_an_older_live_parent() {
        let parent = parent_process_id().unwrap_or(0);
        assert_ne!(parent, 0);
        let watch = ProcessWatch::open_older(parent);
        assert!(watch.is_some_and(|w| w.is_alive()));
    }

    #[test]
    fn a_child_started_later_is_no_parent_to_follow() {
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
            .unwrap_or_else(|_| std::process::abort());
        assert!(ProcessWatch::open_older(child.id()).is_none());
        let _ = child.wait();
    }

    #[test]
    fn an_ended_process_is_not_alive() {
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
            .unwrap_or_else(|_| std::process::abort());
        // A handle held before the end keeps answering for that process.
        let handle = {
            #[expect(unsafe_code, reason = "test opens a handle owned by the watch")]
            // SAFETY: plain arguments; the handle is owned by the watch below.
            let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, child.id()) };
            raw.ok().map(|h| ProcessWatch {
                handle: h.0 as isize,
            })
        };
        let _ = child.wait();
        assert!(handle.is_some_and(|w| !w.is_alive()));
    }
}
