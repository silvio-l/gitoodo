//! Automations: jobs the background service runs on a schedule (#346).
//!
//! [`schedule`] holds the pure time logic and the persisted scheduler state; no job execution or
//! network code lives here. [`prompt`] adds prompt automations: prechecks, local job config and the
//! run history (#349). [`overview`] is what the app lists and edits of them (#351).
//! [`queue_jobs`] keeps automations from working the queue, the autopilot's job (#953).
//! [`error`] names why a job file or a change was refused (#1088).
//! [`command`] runs a command of the user's configuration with a restricted environment.

pub mod command;
pub mod error;
pub mod events;
pub mod overview;
pub mod prompt;
pub mod queue_jobs;
pub mod schedule;
