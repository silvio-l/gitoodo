//! Pure core of the dispatcher (spec 7 to 9): fair share across repositories, host choice, leases, worktree naming and git
//! handling, hang policy, merge and the sweeper's selection. No PTY, no scheduling loop; time and
//! state are passed in so every decision is deterministic.

pub mod fair;
pub mod fault;
pub mod handover;
pub mod hang;
pub mod host;
pub mod lease;
pub mod merge;
pub mod overlap;
pub mod pool;
pub mod pr_queue;
pub mod remote_runs;
pub mod satellite;
pub mod slots;
pub mod sweeper;
pub mod update;
pub mod usage;
pub mod worktree;
