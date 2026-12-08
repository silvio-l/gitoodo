//! Killing a child process tree when this process exits or is terminated (#2477): a Windows
//! job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. When the parent is terminated with
//! `TerminateProcess` (no Rust destructors run), Windows closes its handles and ends every
//! process assigned to the job.

use std::mem::{offset_of, size_of};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

/// A Windows job object configured to terminate all assigned processes when its handle closes.
#[derive(Debug)]
pub struct ChildJob {
    /// The raw handle value (a `HANDLE` is no `Send`); owned, closed in `Drop`.
    handle: isize,
}

impl ChildJob {
    /// Creates an anonymous job object that kills all assigned processes on close.
    ///
    /// # Errors
    /// Returns an I/O error if the job object cannot be created or configured.
    pub fn kill_on_close() -> std::io::Result<Self> {
        #[expect(
            unsafe_code,
            reason = "creates an anonymous job object handle owned and closed by ChildJob"
        )]
        // SAFETY: no security attributes or name; the returned handle is owned by `job`.
        let handle = unsafe { CreateJobObjectW(None, None) }.map_err(io_err)?;
        let job = Self {
            handle: handle.0 as isize,
        };
        job.set_process_limit(None)?;
        Ok(job)
    }

    fn set_process_limit(&self, active_limit: Option<u32>) -> std::io::Result<()> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if let Some(limit) = active_limit {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            info.BasicLimitInformation.ActiveProcessLimit = limit;
        }
        let len = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|_| std::io::Error::other("job info size overflow"))?;
        #[expect(
            unsafe_code,
            reason = "configures kill-on-close on the owned job object handle"
        )]
        // SAFETY: `self.raw()` is a live job handle and `info` is a valid
        // `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` whose byte length is `len`.
        unsafe {
            SetInformationJobObject(
                self.raw(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                len,
            )
        }
        .map_err(io_err)
    }

    /// Assigns the process `pid` (and its future descendants) to this job object.
    ///
    /// # Errors
    /// Returns an I/O error if the process cannot be opened or assigned.
    pub fn assign_pid(&self, pid: u32) -> std::io::Result<()> {
        #[expect(
            unsafe_code,
            reason = "opens a process handle for job assignment and closes it below"
        )]
        // SAFETY: plain arguments; the handle is closed before returning.
        let process = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) }
            .map_err(io_err)?;
        #[expect(
            unsafe_code,
            reason = "assigns the opened process handle to the owned job object"
        )]
        // SAFETY: `self.raw()` is a live job handle and `process` is a live process handle
        // opened with `PROCESS_SET_QUOTA | PROCESS_TERMINATE`.
        let result = unsafe { AssignProcessToJobObject(self.raw(), process) };
        #[expect(
            unsafe_code,
            reason = "closes the temporary process handle taken above"
        )]
        // SAFETY: `process` came from `OpenProcess` and is closed once.
        let _ = unsafe { CloseHandle(process) };
        result.map_err(io_err)
    }

    /// Takes a snapshot of the job's live process IDs.
    ///
    /// # Errors
    /// Returns an I/O error if Windows cannot list the job's processes.
    fn active_pids(&self) -> std::io::Result<Vec<u32>> {
        // The fixed header is followed by a variable-length, pointer-aligned PID array.
        const HEADER: usize = offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
        const HEADER_WORDS: usize = HEADER / size_of::<usize>();
        let mut capacity = 32;
        loop {
            let words = HEADER_WORDS + capacity;
            let len = words
                .checked_mul(size_of::<usize>())
                .and_then(|bytes| u32::try_from(bytes).ok())
                .ok_or_else(|| std::io::Error::other("job process list size overflow"))?;
            let mut buffer = vec![0_usize; words];
            #[expect(
                unsafe_code,
                reason = "queries the job into an aligned variable-size buffer"
            )]
            // SAFETY: the job handle is live and the buffer is writable for exactly len bytes.
            let queried = unsafe {
                QueryInformationJobObject(
                    Some(self.raw()),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    len,
                    None,
                )
            };
            match queried {
                Ok(()) => {
                    #[expect(unsafe_code, reason = "reads the fixed header filled by Windows")]
                    // SAFETY: the aligned buffer holds at least one full list structure.
                    let header =
                        unsafe { *buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
                    if header.NumberOfProcessIdsInList == header.NumberOfAssignedProcesses {
                        let count = header.NumberOfProcessIdsInList as usize;
                        let pids = buffer[HEADER_WORDS..].get(..count).ok_or_else(|| {
                            std::io::Error::other("invalid job process list length")
                        })?;
                        return Ok(pids
                            .iter()
                            .filter_map(|&pid| u32::try_from(pid).ok())
                            .collect());
                    }
                }
                Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => {}
                Err(error) => return Err(io_err(error)),
            }
            capacity *= 2;
        }
    }

    /// Ends the other members of the job while the calling process remains in it. The limit
    /// blocks new members while the caller remains alive. The returned IDs each carry the
    /// result of requesting termination, or `false` if that process has already ended.
    ///
    /// # Errors
    /// Returns an error if the job cannot be limited or queried.
    pub fn end_other_processes(&self) -> std::io::Result<Vec<(u32, std::io::Result<bool>)>> {
        self.set_process_limit(Some(1))?;
        let own = std::process::id();
        Ok(self
            .active_pids()?
            .into_iter()
            .filter(|&pid| pid != own)
            .map(|pid| (pid, self.end_member(pid)))
            .collect())
    }

    fn end_member(&self, pid: u32) -> std::io::Result<bool> {
        #[expect(
            unsafe_code,
            reason = "opens a process handle and checks job membership"
        )]
        // SAFETY: plain arguments. A successful handle is closed below.
        let process = match unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        } {
            Ok(process) => process,
            Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(false),
            Err(error) => return Err(io_err(error)),
        };
        let mut member = windows::core::BOOL(0);
        #[expect(
            unsafe_code,
            reason = "verifies and ends the process through the same handle"
        )]
        // SAFETY: both handles are live and `member` is a valid output pointer. Checking the
        // job here prevents killing an unrelated process that reused a PID from the snapshot.
        let result = unsafe {
            IsProcessInJob(process, Some(self.raw()), &raw mut member).and_then(|()| {
                if !member.as_bool() || WaitForSingleObject(process, 0) == WAIT_OBJECT_0 {
                    return Ok(false);
                }
                match TerminateProcess(process, 1) {
                    Ok(()) => Ok(true),
                    Err(_) if WaitForSingleObject(process, 0) == WAIT_OBJECT_0 => Ok(false),
                    Err(error) => Err(error),
                }
            })
        };
        #[expect(unsafe_code, reason = "closes the process handle opened above")]
        // SAFETY: the live handle is closed exactly once.
        let _ = unsafe { CloseHandle(process) };
        result.map_err(io_err)
    }

    /// Spawns `command` suspended, assigns it to this job object before it runs any code, and
    /// then resumes its threads. If assignment or resuming fails, the child is terminated and an
    /// error is returned so no untracked process can survive.
    ///
    /// # Errors
    /// Returns an I/O error if spawning, assigning to the job, or resuming fails.
    pub fn spawn(
        &self,
        command: &mut std::process::Command,
    ) -> std::io::Result<std::process::Child> {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_SUSPENDED.0);
        let mut child = command.spawn()?;
        if let Err(error) = self.assign_and_resume(child.id()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok(child)
    }

    /// Assigns a suspended process to the job before resuming it.
    ///
    /// # Errors
    /// Returns an error if assignment or resuming fails. The caller must terminate the child.
    pub fn assign_and_resume(&self, pid: u32) -> std::io::Result<()> {
        self.assign_pid(pid)?;
        if crate::suspend_processes(&[pid], false) == 0 {
            return Err(std::io::Error::other(
                "could not resume child process after job assignment",
            ));
        }
        Ok(())
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.handle as *mut core::ffi::c_void)
    }
}

impl Drop for ChildJob {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "closes the job object handle owned by this value"
        )]
        // SAFETY: the handle came from `CreateJobObjectW` and is closed exactly once.
        let _ = unsafe { CloseHandle(self.raw()) };
    }
}

fn io_err(error: windows::core::Error) -> std::io::Error {
    std::io::Error::from_raw_os_error(error.code().0)
}
