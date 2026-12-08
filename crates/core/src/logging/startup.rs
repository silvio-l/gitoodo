//! `start_timings` (#940): how long the window took after a start until it showed content, until
//! the sidebar had every repository and until every account and repository had answered.
//!
//! The payload comes from the frontend and is untrusted: only numbers and a flag, unknown fields
//! are rejected, so no name, title or address can reach the log through it.

use serde::Deserialize;

/// Longest time logged; a later stage (a window opened hours after the start) is capped.
const MAX_MS: u32 = 24 * 60 * 60 * 1000;

/// The window's start stages, in milliseconds since the page started loading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StartTimings {
    /// Something to look at: the last view from earlier or the first answer.
    pub first_content_ms: Option<u32>,
    /// Every repository of the sidebar has data (from earlier or fresh); no placeholder left.
    pub sidebar_ms: Option<u32>,
    /// Every account and repository answered at least once.
    pub all_loaded_ms: Option<u32>,
    pub accounts: u32,
    pub repos: u32,
    /// The first content came from the stored last view.
    pub from_earlier: bool,
}

fn capped(value: Option<u32>) -> Option<u32> {
    value.map(|v| v.min(MAX_MS))
}

/// Writes the `start_timings` event (info).
pub fn record(timings: &StartTimings) {
    tracing::info!(
        event = "start_timings",
        component = "frontend",
        first_content_ms = capped(timings.first_content_ms),
        sidebar_ms = capped(timings.sidebar_ms),
        all_loaded_ms = capped(timings.all_loaded_ms),
        accounts = timings.accounts,
        repos = timings.repos,
        from_earlier = timings.from_earlier,
        "window start stages"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_takes_numbers_only() {
        let ok = r#"{"firstContentMs":12,"sidebarMs":40,"allLoadedMs":null,"accounts":2,"repos":34,"fromEarlier":true}"#;
        let parsed: StartTimings = serde_json::from_str(ok).expect("parse");
        assert_eq!(parsed.first_content_ms, Some(12));
        assert_eq!(parsed.all_loaded_ms, None);
        let extra = r#"{"firstContentMs":1,"sidebarMs":1,"allLoadedMs":1,"accounts":1,"repos":1,"fromEarlier":false,"repo":"o/r"}"#;
        assert!(serde_json::from_str::<StartTimings>(extra).is_err());
        assert_eq!(capped(Some(u32::MAX)), Some(MAX_MS));
    }
}
