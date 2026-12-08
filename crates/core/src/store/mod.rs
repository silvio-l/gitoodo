//! Persistent state in a caller-supplied directory: settings, seen-ids and viewed items.
//! Tokens never live here; they belong to the OS keychain.

pub mod asks;
pub mod chat;
pub mod detached;
pub(crate) mod fsutil;
pub mod mobile;
pub mod prompts;
pub mod rating;
pub mod reminder;
pub mod seen;
pub mod settings;
pub mod start_view;
pub mod support;
pub mod transfer;
pub mod viewed;
pub mod views;
pub mod window;

pub use asks::{load_asks, save_asks};
pub use detached::{
    DetachedWindow, Rect, inner_areas, load_detached_window, place_detached, save_detached_window,
};
pub use prompts::{load_prompts, save_prompts};
pub use rating::{load_rating, save_rating};
pub use seen::{AccountSeen, SeenIds, SeenState, load_seen, save_seen};
pub use settings::{
    AccountConfig, Language, LoadOutcome, NotificationType, Settings, Theme, load_settings,
    save_settings,
};
pub use support::{SupportState, load_support, save_support};
pub use viewed::{AccountViewed, SeenMarks, SnoozeMarks, ViewedState, load_viewed, save_viewed};
pub use views::{
    DashboardConfig, IssueFilterConfig, RepoScope, ViewConfig, ViewType, ViewsError, WatchedRepo,
    add_view, default_views, move_view, remove_view,
};
pub use window::{WindowSize, fit_size, load_window_size, save_window_size};

/// Errors of the file store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("file access failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not encode state: {0}")]
    Encode(#[from] serde_json::Error),
    /// The file was written by a newer app version; it is left untouched.
    #[error("state file has schema version {found}, this build supports up to {supported}")]
    UnsupportedVersion { found: u64, supported: u64 },
}
