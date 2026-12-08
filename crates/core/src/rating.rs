//! When to offer the system's native rating request in store builds (#76). Pure rules over a few
//! local counters; the clock, the app version and the "calm moment" facts are passed in. The
//! platform call itself lives in the Tauri shell (`src-tauri/src/rating.rs`).
//!
//! The rules: only after success (enough answered questions over enough days, no recent error),
//! never right after startup or while an answer is in flight, never in the UI automation mode,
//! never while the UI is busy (onboarding or setup open, an error visible), only in an install
//! that really came from the store, at most once per app version and per 120 days, never in the
//! same session as or within 14 days of another ask (`crate::asks`), never again after "don't
//! ask again", and never when switched off in the settings. There is no satisfaction
//! pre-question and no incentive.
//!
//! The counters keep "requested" apart from the result. macOS reports nothing back (the system
//! decides whether anything is shown, and a submitted review is not measurable); the Windows
//! store call returns a status, which is counted per outcome. A Windows `NetworkError` gives the
//! version slot back and allows a new try after 7 days.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const DAY: i64 = 86_400;
/// Answered questions needed before the first request.
pub const MIN_ANSWERS: u32 = 10;
/// Days between the first answered question and the request.
pub const MIN_DAYS_IN_USE: i64 = 14;
/// Days without an error (failed sync or answer) before a request.
pub const MIN_DAYS_WITHOUT_ERROR: i64 = 7;
/// Days between two requests.
pub const MIN_DAYS_BETWEEN: i64 = 120;
/// Seconds the app must have been running, so a request never lands right at startup.
pub const MIN_UPTIME_SECS: i64 = 600;
/// Days after a Windows `NetworkError` before the request is tried again.
pub const NETWORK_RETRY_DAYS: i64 = 7;

/// Upper bound for every counter; keeps arithmetic safe against a hand-edited file.
const MAX_COUNT: u32 = 1_000_000;

/// Local counters, persisted in `rating.json`. Never sent anywhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RatingState {
    /// Questions answered from the app.
    pub answered: u32,
    /// Unix seconds of the first answered question, 0 = none yet.
    pub first_answer_at: i64,
    /// Unix seconds of the last failed sync or answer, 0 = none.
    pub last_error_at: i64,
    /// "Don't ask again": no request ever again.
    pub declined: bool,
    /// How often the system request was started (not: shown, not: submitted).
    pub requested: u32,
    /// Unix seconds of the last request, 0 = never.
    pub last_requested_at: i64,
    /// App version of the last request, empty = never.
    pub last_requested_version: String,
    /// Windows only: how often each store status came back (`Succeeded`, `NetworkError`, ...);
    /// `UpdatedExistingRatingOrReview` counts the successes that changed an earlier review.
    pub outcomes: BTreeMap<String, u32>,
    /// Time and version of the request before the last one; restored when the last one ended in
    /// a `NetworkError`, so that request does not use up the version slot.
    pub previous_requested_at: i64,
    pub previous_requested_version: String,
    /// Unix seconds of the last `NetworkError` (Windows), 0 = none.
    pub network_error_at: i64,
}

/// The Windows store status of a finished request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreResult<'a> {
    /// `Succeeded`, `CanceledByUser`, `NetworkError`, `Error` or `Other`.
    pub status: &'a str,
    /// `UpdatedExistingRatingOrReview` (`WasUpdated` in the WinRT projection).
    pub updated_existing: bool,
}

/// Status name of a request that could not reach the store.
pub const NETWORK_ERROR: &str = "NetworkError";
/// Outcome key for a success that only updated an earlier rating or review.
pub const UPDATED_EXISTING: &str = "UpdatedExistingRatingOrReview";

/// Facts of the moment a request is considered.
#[derive(Debug, Clone, Copy)]
pub struct Moment<'a> {
    /// The "rating prompt" switch in the settings.
    pub enabled: bool,
    pub app_version: &'a str,
    /// Unix seconds.
    pub now: i64,
    /// Seconds since the app started.
    pub uptime_secs: i64,
    /// An answer is being posted right now.
    pub answer_in_flight: bool,
    /// The app runs in the UI automation mode (`GITOODO_UI_AUTOMATION`).
    pub automation: bool,
    /// The frontend reports a calm UI: no onboarding or setup open, no error bar visible.
    pub ui_calm: bool,
    /// The install really came from the store (MAS receipt, real package identity).
    pub store_install: bool,
    /// The shared cap with the support card allows an ask now (`crate::asks`).
    pub ask_cap_open: bool,
}

/// Why no request is made now; used for tests and debug logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Disabled,
    Declined,
    NotStoreInstall,
    Automation,
    NotCalm,
    UiBusy,
    NetworkRetry,
    TooFewAnswers,
    TooEarly,
    RecentError,
    AlreadyThisVersion,
    TooSoonAfterLast,
    /// Another ask (rating or support) ran this session or less than 14 days ago.
    RecentAsk,
}

impl RatingState {
    pub fn record_answer(&mut self, now: i64) {
        self.answered = self.answered.saturating_add(1).min(MAX_COUNT);
        if self.first_answer_at <= 0 {
            self.first_answer_at = now;
        }
    }

    pub fn record_error(&mut self, now: i64) {
        self.last_error_at = now;
    }

    /// "Don't ask again".
    pub fn decline(&mut self) {
        self.declined = true;
    }

    /// Marks that the system request is being started now.
    pub fn record_request(&mut self, now: i64, app_version: &str) {
        self.requested = self.requested.saturating_add(1).min(MAX_COUNT);
        self.previous_requested_at = self.last_requested_at;
        self.previous_requested_version = std::mem::take(&mut self.last_requested_version);
        self.last_requested_at = now;
        app_version.clone_into(&mut self.last_requested_version);
    }

    /// Records the Windows store status of the request started at `requested_at`. A
    /// `NetworkError` gives that request's version slot back (time and version of the request
    /// before it return) and starts the 7-day wait. Returns whether the slot was given back, so
    /// the caller can withdraw the ask from the shared cap as well.
    pub fn record_result(&mut self, result: StoreResult<'_>, requested_at: i64, now: i64) -> bool {
        self.record_outcome(result.status);
        if result.status == "Succeeded" && result.updated_existing {
            self.record_outcome(UPDATED_EXISTING);
        }
        if result.status != NETWORK_ERROR {
            return false;
        }
        self.network_error_at = now;
        if self.last_requested_at != requested_at {
            return false;
        }
        self.last_requested_at = self.previous_requested_at;
        self.last_requested_version = std::mem::take(&mut self.previous_requested_version);
        self.previous_requested_at = 0;
        true
    }

    /// Counts a store status (Windows); the name is the status, never user content.
    pub fn record_outcome(&mut self, status: &str) {
        let count = self.outcomes.entry(status.to_owned()).or_insert(0);
        *count = count.saturating_add(1).min(MAX_COUNT);
    }

    /// `Ok(())` when the request should be made now, otherwise the reason to wait.
    ///
    /// # Errors
    /// The first rule that holds the request back.
    pub fn check(&self, m: &Moment<'_>) -> Result<(), Hold> {
        if !m.enabled {
            return Err(Hold::Disabled);
        }
        if self.declined {
            return Err(Hold::Declined);
        }
        if !m.store_install {
            return Err(Hold::NotStoreInstall);
        }
        if m.automation {
            return Err(Hold::Automation);
        }
        if m.answer_in_flight || m.uptime_secs < MIN_UPTIME_SECS {
            return Err(Hold::NotCalm);
        }
        if !m.ui_calm {
            return Err(Hold::UiBusy);
        }
        if self.network_error_at > 0 && m.now - self.network_error_at < NETWORK_RETRY_DAYS * DAY {
            return Err(Hold::NetworkRetry);
        }
        if self.answered < MIN_ANSWERS {
            return Err(Hold::TooFewAnswers);
        }
        if self.first_answer_at <= 0 || m.now - self.first_answer_at < MIN_DAYS_IN_USE * DAY {
            return Err(Hold::TooEarly);
        }
        if self.last_error_at > 0 && m.now - self.last_error_at < MIN_DAYS_WITHOUT_ERROR * DAY {
            return Err(Hold::RecentError);
        }
        if self.requested > 0 {
            if self.last_requested_version == m.app_version {
                return Err(Hold::AlreadyThisVersion);
            }
            if self.last_requested_at > 0 && m.now - self.last_requested_at < MIN_DAYS_BETWEEN * DAY
            {
                return Err(Hold::TooSoonAfterLast);
            }
        }
        if !m.ask_cap_open {
            return Err(Hold::RecentAsk);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_800_000_000;

    fn moment(now: i64) -> Moment<'static> {
        Moment {
            enabled: true,
            app_version: "1.0.0",
            now,
            uptime_secs: 3_600,
            answer_in_flight: false,
            automation: false,
            ui_calm: true,
            store_install: true,
            ask_cap_open: true,
        }
    }

    /// Ten answers starting at `START`; returns the state and "now" = `days` days later.
    fn used(days: i64) -> (RatingState, i64) {
        let mut s = RatingState::default();
        for i in 0..i64::from(MIN_ANSWERS) {
            s.record_answer(START + i * 60);
        }
        (s, START + days * DAY)
    }

    #[test]
    fn asks_after_enough_answers_over_enough_days() {
        let (s, now) = used(MIN_DAYS_IN_USE);
        assert_eq!(s.check(&moment(now)), Ok(()));
    }

    #[test]
    fn waits_for_answers_and_days() {
        let (s, now) = used(MIN_DAYS_IN_USE - 1);
        assert_eq!(s.check(&moment(now)), Err(Hold::TooEarly));
        let mut few = RatingState::default();
        for _ in 1..MIN_ANSWERS {
            few.record_answer(START);
        }
        assert_eq!(
            few.check(&moment(START + 60 * DAY)),
            Err(Hold::TooFewAnswers)
        );
        assert_eq!(
            RatingState::default().check(&moment(START)),
            Err(Hold::TooFewAnswers)
        );
    }

    #[test]
    fn a_recent_error_holds_back_until_a_quiet_week_passed() {
        let (mut s, now) = used(30);
        s.record_error(now - (MIN_DAYS_WITHOUT_ERROR * DAY - 1));
        assert_eq!(s.check(&moment(now)), Err(Hold::RecentError));
        s.record_error(now - MIN_DAYS_WITHOUT_ERROR * DAY);
        assert_eq!(s.check(&moment(now)), Ok(()));
    }

    #[test]
    fn never_at_startup_or_during_an_answer() {
        let (s, now) = used(30);
        let early = Moment {
            uptime_secs: MIN_UPTIME_SECS - 1,
            ..moment(now)
        };
        assert_eq!(s.check(&early), Err(Hold::NotCalm));
        let busy = Moment {
            answer_in_flight: true,
            ..moment(now)
        };
        assert_eq!(s.check(&busy), Err(Hold::NotCalm));
    }

    #[test]
    fn once_per_version_and_once_per_120_days() {
        let (mut s, now) = used(30);
        s.record_request(now, "1.0.0");
        let later = now + MIN_DAYS_BETWEEN * DAY;
        assert_eq!(s.check(&moment(later)), Err(Hold::AlreadyThisVersion));
        let next_version = |t| Moment {
            app_version: "1.0.1",
            ..moment(t)
        };
        assert_eq!(
            s.check(&next_version(later - 1)),
            Err(Hold::TooSoonAfterLast)
        );
        assert_eq!(s.check(&next_version(later)), Ok(()));
    }

    #[test]
    fn decline_is_permanent_and_the_switch_wins() {
        let (mut s, now) = used(400);
        let off = Moment {
            enabled: false,
            ..moment(now)
        };
        assert_eq!(s.check(&off), Err(Hold::Disabled));
        s.decline();
        assert_eq!(s.check(&moment(now)), Err(Hold::Declined));
        assert_eq!(s.check(&moment(now + 5_000 * DAY)), Err(Hold::Declined));
    }

    #[test]
    fn requested_and_outcomes_are_counted_separately() {
        let mut s = RatingState::default();
        s.record_request(START, "1.0.0");
        s.record_outcome("Succeeded");
        s.record_outcome("Succeeded");
        s.record_outcome("NetworkError");
        assert_eq!(s.requested, 1);
        assert_eq!(s.outcomes["Succeeded"], 2);
        assert_eq!(s.outcomes["NetworkError"], 1);
    }

    #[test]
    fn first_answer_time_is_kept() {
        let mut s = RatingState::default();
        s.record_answer(100);
        s.record_answer(200);
        assert_eq!(s.first_answer_at, 100);
    }

    #[test]
    fn never_in_automation_mode() {
        let (s, now) = used(30);
        let auto = Moment {
            automation: true,
            ..moment(now)
        };
        assert_eq!(s.check(&auto), Err(Hold::Automation));
    }

    #[test]
    fn never_while_the_ui_is_busy() {
        let (s, now) = used(30);
        let busy = Moment {
            ui_calm: false,
            ..moment(now)
        };
        assert_eq!(s.check(&busy), Err(Hold::UiBusy));
    }

    #[test]
    fn never_outside_a_store_install() {
        let (s, now) = used(30);
        let sideloaded = Moment {
            store_install: false,
            ..moment(now)
        };
        assert_eq!(s.check(&sideloaded), Err(Hold::NotStoreInstall));
    }

    #[test]
    fn never_right_after_another_ask() {
        let (s, now) = used(30);
        let capped = Moment {
            ask_cap_open: false,
            ..moment(now)
        };
        assert_eq!(s.check(&capped), Err(Hold::RecentAsk));
    }

    #[test]
    fn network_error_gives_the_version_slot_back_and_retries_after_a_week() {
        let (mut s, now) = used(30);
        s.record_request(now, "1.0.0");
        let failed = StoreResult {
            status: NETWORK_ERROR,
            updated_existing: false,
        };
        assert!(s.record_result(failed, now, now + 5));
        assert_eq!(s.outcomes[NETWORK_ERROR], 1);
        assert_eq!(s.requested, 1, "the start is still counted");
        let week = NETWORK_RETRY_DAYS * DAY;
        assert_eq!(s.check(&moment(now + week)), Err(Hold::NetworkRetry));
        // Same version, one week after the error: the slot was not used up.
        assert_eq!(s.check(&moment(now + 5 + week)), Ok(()));
    }

    #[test]
    fn network_error_keeps_the_slot_of_an_earlier_request() {
        let (mut s, now) = used(30);
        s.record_request(now, "1.0.0");
        let later = now + MIN_DAYS_BETWEEN * DAY;
        s.record_request(later, "1.1.0");
        let failed = StoreResult {
            status: NETWORK_ERROR,
            updated_existing: false,
        };
        assert!(s.record_result(failed, later, later));
        assert_eq!(s.last_requested_version, "1.0.0");
        assert_eq!(s.last_requested_at, now);
        let retry = Moment {
            app_version: "1.1.0",
            ..moment(later + NETWORK_RETRY_DAYS * DAY)
        };
        assert_eq!(s.check(&retry), Ok(()));
    }

    #[test]
    fn other_results_use_up_the_slot() {
        let (mut s, now) = used(30);
        s.record_request(now, "1.0.0");
        for status in ["Succeeded", "CanceledByUser", "Error", "Other"] {
            let result = StoreResult {
                status,
                updated_existing: false,
            };
            assert!(!s.record_result(result, now, now));
        }
        assert_eq!(
            s.check(&moment(now + 400 * DAY)),
            Err(Hold::AlreadyThisVersion)
        );
        assert_eq!(s.network_error_at, 0);
    }

    #[test]
    fn an_updated_review_is_counted_on_top_of_the_success() {
        let mut s = RatingState::default();
        s.record_request(START, "1.0.0");
        let updated = StoreResult {
            status: "Succeeded",
            updated_existing: true,
        };
        s.record_result(updated, START, START);
        assert_eq!(s.outcomes["Succeeded"], 1);
        assert_eq!(s.outcomes[UPDATED_EXISTING], 1);
    }
}
