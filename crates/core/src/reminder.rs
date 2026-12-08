//! Local reminder before the deadline (`Frist:`) of a question to me. The reminder is a system
//! notification on this device only: nothing is posted to the issue and nobody else is told.
//!
//! A deadline is a date without a time and counts until the end of that day in the local time
//! zone. The reminder is due `lead` before that end; a question first seen later than that gets
//! it halfway between first sight and the end instead. Each question is reminded at most once,
//! also across restarts (the state is persisted by `store::reminder`).

use crate::sync::QuestionEntry;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::{Date, Duration, Month, OffsetDateTime, UtcOffset};

/// Fired entries are kept this long after the deadline, so a question that is still listed is not
/// reminded again; then they are dropped.
const KEEP_AFTER_END: Duration = Duration::days(7);

/// How long before the deadline the reminder comes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderLead {
    TwoHours,
    #[default]
    Day,
}

impl ReminderLead {
    #[must_use]
    pub const fn duration(self) -> Duration {
        match self {
            Self::TwoHours => Duration::hours(2),
            Self::Day => Duration::days(1),
        }
    }
}

/// Reminder choices in the settings file; on with one day lead by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReminderConfig {
    pub enabled: bool,
    pub lead: ReminderLead,
}

impl Default for ReminderConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            lead: ReminderLead::Day,
        }
    }
}

/// End of the deadline day (the next local midnight) for a `YYYY-MM-DD` date; `None` when the
/// text is not a real calendar date.
#[must_use]
pub fn deadline_end(date: &str, offset: UtcOffset) -> Option<OffsetDateTime> {
    let mut parts = date.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    let date = Date::from_calendar_date(
        year.parse().ok()?,
        Month::try_from(month.parse::<u8>().ok()?).ok()?,
        day.parse().ok()?,
    )
    .ok()?;
    Some(date.midnight().assume_offset(offset) + Duration::days(1))
}

/// When the reminder is due; `None` when the deadline already passed at first sight.
#[must_use]
pub fn remind_at(
    first_seen: OffsetDateTime,
    end: OffsetDateTime,
    lead: Duration,
) -> Option<OffsetDateTime> {
    let remaining = end - first_seen;
    if remaining <= Duration::ZERO {
        return None;
    }
    Some(if remaining <= lead {
        first_seen + remaining / 2
    } else {
        end - lead
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderEntry {
    /// Unix seconds of the first poll that listed the question with a deadline.
    pub first_seen: i64,
    /// Unix seconds of the end of the deadline day.
    pub end: i64,
    pub fired: bool,
}

/// What was already reminded, per account and `<repo>#<number>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReminderState {
    pub schema_version: u32,
    pub accounts: BTreeMap<String, BTreeMap<String, ReminderEntry>>,
}

impl Default for ReminderState {
    fn default() -> Self {
        Self {
            schema_version: 1,
            accounts: BTreeMap::new(),
        }
    }
}

/// A question to remind about now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReminder {
    pub repo: String,
    pub number: u64,
    /// `YYYY-MM-DD`.
    pub deadline: String,
}

/// Earliest valid deadline of a question, with its end.
fn earliest(entry: &QuestionEntry, offset: UtcOffset) -> Option<(&str, OffsetDateTime)> {
    entry
        .blocks
        .iter()
        .filter_map(|b| b.deadline.as_deref())
        .filter_map(|d| deadline_end(d, offset).map(|end| (d, end)))
        .min_by_key(|(_, end)| *end)
}

fn stamp(value: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(value).ok()
}

impl ReminderState {
    /// Questions of `account` whose reminder is due at `now`, each marked as reminded. `entries`
    /// are the open questions to me (locally answered ones already removed). Nothing happens
    /// while the reminders are off.
    pub fn collect_due(
        &mut self,
        account: &str,
        entries: &[QuestionEntry],
        config: ReminderConfig,
        now: OffsetDateTime,
        offset: UtcOffset,
    ) -> Vec<DueReminder> {
        let mut due = Vec::new();
        if !config.enabled {
            return due;
        }
        let known = self.accounts.entry(account.to_owned()).or_default();
        let mut listed = Vec::new();
        for entry in entries {
            let Some((date, end)) = earliest(entry, offset) else {
                continue;
            };
            let key = format!("{}#{}", entry.repo, entry.number);
            let slot = known.entry(key.clone()).or_insert(ReminderEntry {
                first_seen: now.unix_timestamp(),
                end: end.unix_timestamp(),
                fired: false,
            });
            listed.push(key);
            slot.end = end.unix_timestamp();
            if slot.fired {
                continue;
            }
            let first = stamp(slot.first_seen).unwrap_or(now);
            if let Some(at) = remind_at(first, end, config.lead.duration())
                && now >= at
                && now < end
            {
                slot.fired = true;
                due.push(DueReminder {
                    repo: entry.repo.clone(),
                    number: entry.number,
                    deadline: date.to_owned(),
                });
            }
        }
        // Questions that are gone (answered, closed) and never reminded are forgotten; reminded
        // ones stay until a week after the deadline.
        known.retain(|key, slot| {
            if slot.fired {
                stamp(slot.end).is_some_and(|end| end + KEEP_AFTER_END > now)
            } else {
                listed.contains(key)
            }
        });
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::IssueKind;
    use crate::question::{Origin, QuestionBlock};
    use crate::sync::QuestionEntry;

    fn utc(date: &str, hour: u8) -> OffsetDateTime {
        deadline_end(date, UtcOffset::UTC).unwrap() - Duration::days(1)
            + Duration::hours(hour.into())
    }

    fn question(number: u64, deadlines: &[&str]) -> QuestionEntry {
        QuestionEntry {
            repo: "o/r".into(),
            number,
            title: "t".into(),
            author: "a".into(),
            url: "u".into(),
            last_commenter: "x".into(),
            waiting_since: OffsetDateTime::UNIX_EPOCH,
            blocks: deadlines
                .iter()
                .map(|d| QuestionBlock {
                    version: 2,
                    id: "b".into(),
                    kind: crate::question::BlockKind::Worker,
                    origin: Origin::Strict,
                    mention: None,
                    addressee: None,
                    context: Vec::new(),
                    deadline: Some((*d).to_owned()),
                    questions: Vec::new(),
                })
                .collect(),
            kind: IssueKind::Issue,
            body: String::new(),
            comments: Vec::new(),
            checklist: Vec::new(),
            history: Default::default(),
        }
    }

    fn cfg(lead: ReminderLead) -> ReminderConfig {
        ReminderConfig {
            enabled: true,
            lead,
        }
    }

    #[test]
    fn deadline_ends_with_the_local_day() {
        let end = deadline_end("2026-11-20", UtcOffset::UTC).unwrap();
        assert_eq!(end.unix_timestamp(), utc("2026-11-21", 0).unix_timestamp());
        // Berlin (+01:00) ends an hour earlier in UTC; New York (-05:00) five hours later.
        let berlin = deadline_end("2026-11-20", UtcOffset::from_hms(1, 0, 0).unwrap()).unwrap();
        let new_york = deadline_end("2026-11-20", UtcOffset::from_hms(-5, 0, 0).unwrap()).unwrap();
        assert_eq!(end - berlin, Duration::hours(1));
        assert_eq!(new_york - end, Duration::hours(5));
    }

    #[test]
    fn invalid_dates_have_no_end() {
        for bad in [
            "",
            "2026-13-01",
            "2026-02-30",
            "26-11-20",
            "2026-1-2",
            "abc",
            "2026-11-20-1",
        ] {
            assert!(deadline_end(bad, UtcOffset::UTC).is_none(), "{bad}");
        }
    }

    #[test]
    fn reminder_is_one_lead_before_the_end() {
        let end = utc("2026-11-21", 0);
        let seen = end - Duration::days(10);
        assert_eq!(
            remind_at(seen, end, Duration::days(1)),
            Some(end - Duration::days(1))
        );
        assert_eq!(
            remind_at(seen, end, Duration::hours(2)),
            Some(end - Duration::hours(2))
        );
    }

    #[test]
    fn short_notice_is_reminded_at_half_the_remaining_time() {
        let end = utc("2026-11-21", 0);
        let seen = end - Duration::hours(10);
        assert_eq!(
            remind_at(seen, end, Duration::days(1)),
            Some(seen + Duration::hours(5))
        );
        assert_eq!(remind_at(end, end, Duration::days(1)), None);
        assert_eq!(
            remind_at(end + Duration::hours(1), end, Duration::days(1)),
            None
        );
    }

    #[test]
    fn fires_once_and_not_again_after_a_restart() {
        let entries = [question(1, &["2026-11-20"])];
        let mut state = ReminderState::default();
        let early = utc("2026-11-10", 9);
        assert!(
            state
                .collect_due("a", &entries, cfg(ReminderLead::Day), early, UtcOffset::UTC)
                .is_empty()
        );
        let at = utc("2026-11-20", 0) + Duration::minutes(1);
        let due = state.collect_due("a", &entries, cfg(ReminderLead::Day), at, UtcOffset::UTC);
        assert_eq!(
            due,
            vec![DueReminder {
                repo: "o/r".into(),
                number: 1,
                deadline: "2026-11-20".into()
            }]
        );
        // Restart: state round-trips through JSON.
        let mut state: ReminderState =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        let later = at + Duration::hours(3);
        assert!(
            state
                .collect_due("a", &entries, cfg(ReminderLead::Day), later, UtcOffset::UTC)
                .is_empty()
        );
    }

    #[test]
    fn answered_overdue_invalid_and_disabled_never_fire() {
        let at = utc("2026-11-20", 12);
        let ripe = at + Duration::hours(7);
        let mut state = ReminderState::default();
        // Answered question: no longer in the list.
        assert!(
            state
                .collect_due("a", &[], cfg(ReminderLead::Day), at, UtcOffset::UTC)
                .is_empty()
        );
        // Already overdue at first sight, no deadline and an invalid one.
        let entries = [
            question(1, &["2026-11-01"]),
            question(2, &[]),
            question(3, &["2026-02-30"]),
        ];
        assert!(
            state
                .collect_due("a", &entries, cfg(ReminderLead::Day), at, UtcOffset::UTC)
                .is_empty()
        );
        // Switched off.
        let off = ReminderConfig {
            enabled: false,
            lead: ReminderLead::Day,
        };
        let soon = [question(4, &["2026-11-20"])];
        assert!(
            state
                .collect_due("a", &soon, off, at, UtcOffset::UTC)
                .is_empty()
        );
        // Now on again: it is due and fires.
        assert!(
            state
                .collect_due("a", &soon, cfg(ReminderLead::Day), at, UtcOffset::UTC)
                .is_empty()
        );
        assert_eq!(
            state
                .collect_due("a", &soon, cfg(ReminderLead::Day), ripe, UtcOffset::UTC)
                .len(),
            1
        );
    }

    #[test]
    fn earliest_deadline_of_several_blocks_counts() {
        let entries = [question(1, &["2026-11-25", "2026-11-20"])];
        let mut state = ReminderState::default();
        let first = utc("2026-11-10", 9);
        state.collect_due("a", &entries, cfg(ReminderLead::Day), first, UtcOffset::UTC);
        let at = utc("2026-11-20", 0) + Duration::minutes(1);
        let due = state.collect_due("a", &entries, cfg(ReminderLead::Day), at, UtcOffset::UTC);
        assert_eq!(due[0].deadline, "2026-11-20");
    }

    #[test]
    fn state_of_gone_questions_is_pruned_but_fired_ones_stay_for_a_week() {
        let entries = [question(1, &["2026-11-20"]), question(2, &["2026-12-30"])];
        let mut state = ReminderState::default();
        state.collect_due(
            "a",
            &entries,
            cfg(ReminderLead::Day),
            utc("2026-11-10", 9),
            UtcOffset::UTC,
        );
        let at = utc("2026-11-20", 6);
        state.collect_due("a", &entries, cfg(ReminderLead::Day), at, UtcOffset::UTC);
        let known = |s: &ReminderState| s.accounts["a"].keys().cloned().collect::<Vec<_>>();
        assert_eq!(known(&state), ["o/r#1", "o/r#2"]);
        state.collect_due(
            "a",
            &[],
            cfg(ReminderLead::Day),
            at + Duration::hours(1),
            UtcOffset::UTC,
        );
        assert_eq!(known(&state), ["o/r#1"]);
        state.collect_due(
            "a",
            &[],
            cfg(ReminderLead::Day),
            utc("2026-12-05", 0),
            UtcOffset::UTC,
        );
        assert!(known(&state).is_empty());
    }
}
