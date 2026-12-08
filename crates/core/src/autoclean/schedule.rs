//! When the cleanup runs: tier A and B on their intervals, checked hourly. A low disk is not
//! decided here: the dispatcher's disk guard owns that state, its rate limit and the warning
//! (`docs/orchestrator/hygiene.md`), and its pass for a low disk runs
//! [`super::Reason::DiskLow`] after the build output of idle worktrees
//! (`docs/orchestrator/storage-cleanup.md`).

/// How often a scheduled pass looks for due items.
pub const CHECK_EVERY_SECS: i64 = 3_600;
