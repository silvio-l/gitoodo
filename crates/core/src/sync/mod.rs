//! Sync logic: snapshot diffing, notification bundling, counters, backoff and a thin
//! scheduler. Everything except `scheduler` is
//! pure and time-free.

pub mod backoff;
pub mod batch;
pub mod counts;
pub mod dashboard;
pub mod disabled;
pub mod fetch;
pub mod notify;
pub mod questions;
pub mod repo_list;
pub mod scheduler;
pub mod state;

pub use backoff::{MAX_BACKOFF, next_delay};
pub use counts::{
    Counts, ListPlace, LocalAnswers, SnoozedQuestion, account_counts, is_approval,
    is_locally_answered, item_activity, list_place, only_snoozed, prune_answers, question_key,
    unseen_keys, within_autopilot, without_snoozed, without_ungated,
};
pub use dashboard::RepoCounts;
pub use disabled::without_disabled;
pub use fetch::{
    AccountFetch, FetchOptions, FetchProgress, FetchStep, ReadPass, fetch_account, fetch_issue,
};
pub use notify::{NewItems, Toast, ToastItem, diff, plan_toasts, within_scope};
pub use questions::{IssueRead, QuestionEntry, RepoTurn, SnapshotError, question_snapshot};
pub use repo_list::RepoListChange;
pub use scheduler::{ControlHandles, LoopConfig, run_account_loop};
pub use state::{AccountSync, FetchError, StepOutcome, SyncCause};

use crate::model::Issue;

/// What one successful poll of one account returned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Open questions to me ("Fragen an mich" view).
    pub questions: Vec<Issue>,
}

/// Stable id of a question within an account (`repo#number`).
#[must_use]
pub fn question_id(issue: &Issue) -> String {
    format!("{}#{}", issue.repo, issue.number)
}
