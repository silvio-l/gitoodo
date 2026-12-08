//! The shared cap of the two asks the app may show by itself: the native rating request
//! (`crate::rating`, store builds) and the voluntary support card (`docs/support.md`), inline or
//! carried by the weekly review (#707). At most one of them per app session, and at least 14 days
//! between any two, in both directions. The weekly review itself also takes the session's one
//! prompt ([`AskCap::claim_review`]).
//!
//! Only the time of the last ask is shared (`asks.json`), never an answer: what someone chose on
//! the support card ("Später", "Nicht mehr fragen", a link) cannot reach the rating rules, so the
//! rating request can never depend on a satisfaction signal (no review gating).

use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400;
/// Days between two asks of any kind.
pub const MIN_DAYS_BETWEEN_ASKS: i64 = 14;

/// Which ask ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskKind {
    Rating,
    Support,
}

/// The persisted part: when the last ask ran. Local only, never exported or sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AskLedger {
    /// Unix seconds of the last ask of any kind, 0 = never.
    pub last_ask_at: i64,
    /// Kind of the last ask.
    pub last_kind: Option<AskKind>,
    /// The ask before the last one, so a withdrawn ask (rating `NetworkError`) can be undone.
    pub previous_ask_at: i64,
    pub previous_kind: Option<AskKind>,
}

impl AskLedger {
    /// Whether the 14 days since the last ask have passed (a clock set back counts as "not yet").
    #[must_use]
    pub fn days_passed(&self, now: i64) -> bool {
        self.last_ask_at <= 0 || now - self.last_ask_at >= MIN_DAYS_BETWEEN_ASKS * DAY
    }

    fn record(&mut self, kind: AskKind, now: i64) {
        self.previous_ask_at = self.last_ask_at;
        self.previous_kind = self.last_kind;
        self.last_ask_at = now;
        self.last_kind = Some(kind);
    }

    /// Takes back the ask of `kind` started at `at`, if it is still the last one.
    fn withdraw(&mut self, kind: AskKind, at: i64) -> bool {
        if self.last_kind != Some(kind) || self.last_ask_at != at {
            return false;
        }
        self.last_ask_at = self.previous_ask_at;
        self.last_kind = self.previous_kind;
        self.previous_ask_at = 0;
        self.previous_kind = None;
        true
    }
}

/// The ledger plus the in-memory "already asked in this session" flag.
#[derive(Debug, Clone, Default)]
pub struct AskCap {
    pub ledger: AskLedger,
    asked_this_session: bool,
}

impl AskCap {
    #[must_use]
    pub fn new(ledger: AskLedger) -> Self {
        Self {
            ledger,
            asked_this_session: false,
        }
    }

    /// Whether an ask of any kind may run now.
    #[must_use]
    pub fn open(&self, now: i64) -> bool {
        !self.asked_this_session && self.ledger.days_passed(now)
    }

    /// Claims the cap for an ask that runs now: `true` (and recorded) when it was open.
    pub fn claim(&mut self, kind: AskKind, now: i64) -> bool {
        if !self.open(now) {
            return false;
        }
        self.asked_this_session = true;
        self.ledger.record(kind, now);
        true
    }

    /// Gives the 14-day spacing back for an ask that never reached the user (a rating request
    /// that ended in `NetworkError`). The session stays used: one attempt per session.
    pub fn withdraw(&mut self, kind: AskKind, at: i64) -> bool {
        self.ledger.withdraw(kind, at)
    }

    /// The weekly review card (#707) wants to show. It is the session's one prompt, so it
    /// waits when anything already prompted in this session ([`ReviewClaim::Taken`]); otherwise
    /// it takes the session. It carries the support ask only when `carry_support` (the card's
    /// own rules allow an ask) and the 14 days since the last ask have passed; then it is
    /// recorded as a support ask. A review without the ask is no ask: it does not start the
    /// 14-day spacing, or a weekly card would hold every other ask forever.
    pub fn claim_review(&mut self, carry_support: bool, now: i64) -> ReviewClaim {
        if self.asked_this_session {
            return ReviewClaim::Taken;
        }
        self.asked_this_session = true;
        if carry_support && self.ledger.days_passed(now) {
            self.ledger.record(AskKind::Support, now);
            ReviewClaim::WithAsk
        } else {
            ReviewClaim::Plain
        }
    }
}

/// Answer to the weekly review's claim ([`AskCap::claim_review`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewClaim {
    /// This session already prompted: try again in a later session.
    Taken,
    /// Show the review without the support ask.
    Plain,
    /// Show the review with the support ask (recorded as one).
    WithAsk,
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_800_000_000;

    #[test]
    fn one_ask_per_session() {
        let mut cap = AskCap::default();
        assert!(cap.claim(AskKind::Support, START));
        // Even 100 days later, the same session never asks twice.
        assert!(!cap.claim(AskKind::Rating, START + 100 * DAY));
        assert!(!cap.claim(AskKind::Support, START + 100 * DAY));
    }

    #[test]
    fn fourteen_days_between_asks_in_both_directions() {
        for (first, second) in [
            (AskKind::Support, AskKind::Rating),
            (AskKind::Rating, AskKind::Support),
        ] {
            let mut cap = AskCap::default();
            assert!(cap.claim(first, START));
            // A new session with the stored ledger.
            let next = AskCap::new(cap.ledger.clone());
            assert!(!next.open(START + MIN_DAYS_BETWEEN_ASKS * DAY - 1));
            let mut next = next;
            assert!(next.claim(second, START + MIN_DAYS_BETWEEN_ASKS * DAY));
            assert_eq!(next.ledger.last_kind, Some(second));
        }
    }

    #[test]
    fn a_clock_set_back_keeps_the_cap_closed() {
        let ledger = AskLedger {
            last_ask_at: START,
            last_kind: Some(AskKind::Rating),
            ..AskLedger::default()
        };
        assert!(!AskCap::new(ledger).open(START - DAY));
    }

    #[test]
    fn the_weekly_review_is_the_sessions_one_prompt() {
        // Rating asked first: the review waits for a later session.
        let mut cap = AskCap::default();
        assert!(cap.claim(AskKind::Rating, START));
        assert_eq!(cap.claim_review(true, START), ReviewClaim::Taken);
        // Review first: neither rating nor support card in the same session, nor a second review.
        let mut cap = AskCap::default();
        assert_eq!(cap.claim_review(false, START), ReviewClaim::Plain);
        assert!(!cap.claim(AskKind::Rating, START + DAY));
        assert!(!cap.claim(AskKind::Support, START + DAY));
        assert_eq!(cap.claim_review(true, START + DAY), ReviewClaim::Taken);
    }

    #[test]
    fn a_review_without_the_ask_starts_no_spacing() {
        let mut cap = AskCap::default();
        assert_eq!(cap.claim_review(false, START), ReviewClaim::Plain);
        assert_eq!(cap.ledger, AskLedger::default());
        // The next session may ask right away.
        assert!(AskCap::new(cap.ledger).claim(AskKind::Rating, START + DAY));
    }

    #[test]
    fn a_review_carrying_the_ask_counts_in_the_shared_cap() {
        let mut cap = AskCap::default();
        assert_eq!(cap.claim_review(true, START), ReviewClaim::WithAsk);
        assert_eq!(cap.ledger.last_kind, Some(AskKind::Support));
        // No rating for 14 days afterwards.
        let next = AskCap::new(cap.ledger.clone());
        assert!(!next.open(START + MIN_DAYS_BETWEEN_ASKS * DAY - 1));
        assert!(next.open(START + MIN_DAYS_BETWEEN_ASKS * DAY));
        // And within 14 days of a rating the review shows without the ask.
        let mut cap = AskCap::default();
        assert!(cap.claim(AskKind::Rating, START));
        let mut next = AskCap::new(cap.ledger);
        assert_eq!(next.claim_review(true, START + 7 * DAY), ReviewClaim::Plain);
        assert_eq!(next.ledger.last_kind, Some(AskKind::Rating));
    }

    #[test]
    fn a_withdrawn_rating_restores_the_earlier_ask() {
        let mut cap = AskCap::default();
        assert!(cap.claim(AskKind::Support, START));
        let mut cap = AskCap::new(cap.ledger);
        let at = START + 20 * DAY;
        assert!(cap.claim(AskKind::Rating, at));
        assert!(cap.withdraw(AskKind::Rating, at));
        assert_eq!(cap.ledger.last_ask_at, START);
        assert_eq!(cap.ledger.last_kind, Some(AskKind::Support));
        // The session stays used.
        assert!(!cap.open(at + 30 * DAY));
        // Only the matching ask can be withdrawn.
        assert!(!cap.withdraw(AskKind::Support, at));
        assert!(!cap.withdraw(AskKind::Rating, at));
    }
}
