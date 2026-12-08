//! Named pipes for the dispatcher's control channel that only the current user can open.
//!
//! The pipe gets a protected DACL with one entry, full access for the SID of the user running
//! the process (no SYSTEM, no administrators, no inherited entries), and refuses remote clients.
//! On other platforms that part is empty.
//!
//! It also holds the workspace's other calls that need `unsafe`: giving a sign-in file and its
//! folder the same kind of user-only DACL ([`protect_private_path`], #1406), pointing a scheduled-task
//! service's standard error at its log file ([`redirect_stderr`]), taking the service tokens
//! out of the process environment at start ([`take_prefixed_at_start`], all platforms) and
//! pausing a worker's processes while the disk is full (`suspend_processes`, #970) and
//! watching the app that started this process (`ProcessWatch`, #1331) and reading the system's
//! screen-reader flag (`screen_reader_active`, #1385) and the name of the account this process runs
//! as (`account_name`), for agent CLIs that run commands without `USERNAME`, and the power request
//! that keeps a worker computer from idle sleep (`SystemRequired`, #2536).

mod env;
pub use env::take_prefixed_at_start;

#[cfg(windows)]
mod stdio;
#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use stdio::redirect_stderr;

#[cfg(windows)]
pub use win::{
    admits_only_current_user, create_private_pipe, dacl_sddl, protect_private_path, sddl_for_sid,
};

#[cfg(windows)]
mod memory;
#[cfg(windows)]
pub use memory::available_memory_bytes;

#[cfg(windows)]
mod suspend;
#[cfg(windows)]
pub use suspend::suspend_processes;

#[cfg(windows)]
mod assistive;
#[cfg(windows)]
pub use assistive::screen_reader_active;

#[cfg(windows)]
mod account;
#[cfg(windows)]
pub use account::account_name;

#[cfg(windows)]
mod process;
#[cfg(windows)]
pub use process::{ProcessWatch, parent_process_id};

#[cfg(windows)]
mod job;
#[cfg(windows)]
pub use job::ChildJob;

#[cfg(windows)]
mod power;
#[cfg(windows)]
pub use power::SystemRequired;
