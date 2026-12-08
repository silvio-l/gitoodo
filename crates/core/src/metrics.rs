//! Overview metrics derived from forge issue data alone: issues closed per week and the median
//! time from opening to closing. Week boundaries come from the caller as absolute instants, so the
//! user's time zone, daylight saving and locale week start are settled before they reach here.

pub mod loops;
pub mod queue_wait;
pub mod threads;

use serde::Serialize;
use time::OffsetDateTime;

/// Open and close times of one issue as the forge reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IssueTimes {
    pub created_at: OffsetDateTime,
    /// Latest close; forges keep a stale value on some reopened issues.
    pub closed_at: Option<OffsetDateTime>,
    /// Currently open, which overrides a stale `closed_at` after a reopen.
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekCount {
    /// Start of the week as an RFC 3339 instant, echoed from the caller.
    #[serde(with = "time::serde::rfc3339")]
    pub start: OffsetDateTime,
    pub closed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Throughput {
    /// One entry per requested week, oldest first; weeks without closes count zero.
    pub weeks: Vec<WeekCount>,
    /// Issues closed within the whole window.
    pub closed: u32,
    /// Median lead time (opened to closed) of those issues in seconds, `None` without any.
    pub median_lead_secs: Option<i64>,
}

/// Counts closed issues per week and their median lead time. Week `i` spans
/// `[week_starts[i], week_starts[i + 1])`, the last one `[last start, end)`. Open issues are
/// skipped, a reopened and closed-again issue counts once at its latest close.
#[must_use]
pub fn derive(
    issues: &[IssueTimes],
    week_starts: &[OffsetDateTime],
    end: OffsetDateTime,
) -> Throughput {
    let mut weeks: Vec<WeekCount> = week_starts
        .iter()
        .map(|&start| WeekCount { start, closed: 0 })
        .collect();
    let mut leads = Vec::new();
    for issue in issues {
        let Some(closed_at) = issue.closed_at.filter(|_| !issue.open) else {
            continue;
        };
        if closed_at >= end {
            continue;
        }
        // Last week whose start is not after the close.
        let Some(index) = week_starts.iter().rposition(|&start| start <= closed_at) else {
            continue;
        };
        if let Some(week) = weeks.get_mut(index) {
            week.closed += 1;
        }
        leads.push((closed_at - issue.created_at).whole_seconds().max(0));
    }
    Throughput {
        closed: weeks.iter().map(|w| w.closed).sum(),
        weeks,
        median_lead_secs: median(&mut leads),
    }
}

fn median(values: &mut [i64]) -> Option<i64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        // Mean of the two middle values without overflow.
        values[mid - 1] + (values[mid] - values[mid - 1]) / 2
    } else {
        values[mid]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;
    use time::macros::datetime;

    fn closed(created: OffsetDateTime, closed: OffsetDateTime) -> IssueTimes {
        IssueTimes {
            created_at: created,
            closed_at: Some(closed),
            open: false,
        }
    }

    /// Three Monday weeks starting 2026-10-19 in UTC, window ends 2026-11-09.
    fn weeks() -> (Vec<OffsetDateTime>, OffsetDateTime) {
        let first = datetime!(2026-10-19 00:00 UTC);
        (
            vec![
                first,
                first + Duration::weeks(1),
                first + Duration::weeks(2),
            ],
            first + Duration::weeks(3),
        )
    }

    #[test]
    fn counts_closes_per_week() {
        let (starts, end) = weeks();
        let open = datetime!(2026-10-01 12:00 UTC);
        let issues = [
            closed(open, datetime!(2026-10-19 09:00 UTC)),
            closed(open, datetime!(2026-10-25 23:59 UTC)),
            closed(open, datetime!(2026-11-08 10:00 UTC)),
        ];
        let result = derive(&issues, &starts, end);
        let counts: Vec<u32> = result.weeks.iter().map(|w| w.closed).collect();
        assert_eq!(counts, [2, 0, 1], "the empty middle week counts zero");
        assert_eq!(result.closed, 3);
        assert_eq!(result.weeks[1].start, starts[1]);
    }

    #[test]
    fn empty_input_has_empty_weeks_and_no_median() {
        let (starts, end) = weeks();
        let result = derive(&[], &starts, end);
        assert_eq!(result.weeks.len(), 3);
        assert!(result.weeks.iter().all(|w| w.closed == 0));
        assert_eq!(result.closed, 0);
        assert_eq!(result.median_lead_secs, None);
        assert_eq!(derive(&[], &[], end).weeks, []);
    }

    #[test]
    fn median_of_odd_and_even_counts() {
        let (starts, end) = weeks();
        let close = datetime!(2026-10-20 00:00 UTC);
        let lead = |hours: i64| closed(close - Duration::hours(hours), close);
        let odd = derive(&[lead(1), lead(10), lead(3)], &starts, end);
        assert_eq!(odd.median_lead_secs, Some(3 * 3600));
        let even = derive(&[lead(1), lead(10), lead(3), lead(5)], &starts, end);
        assert_eq!(even.median_lead_secs, Some(4 * 3600));
    }

    #[test]
    fn median_only_covers_issues_inside_the_window() {
        let (starts, end) = weeks();
        let early = datetime!(2026-10-18 23:59 UTC);
        let issues = [
            closed(early - Duration::days(30), early),
            closed(end - Duration::days(2), end),
            closed(
                datetime!(2026-10-26 00:00 UTC),
                datetime!(2026-10-27 00:00 UTC),
            ),
        ];
        let result = derive(&issues, &starts, end);
        assert_eq!(
            result.closed, 1,
            "before the first start and at the end are outside"
        );
        assert_eq!(result.median_lead_secs, Some(86_400));
    }

    #[test]
    fn reopened_issues_count_only_when_closed_again() {
        let (starts, end) = weeks();
        let open = datetime!(2026-10-01 00:00 UTC);
        let reopened = IssueTimes {
            created_at: open,
            closed_at: Some(datetime!(2026-10-20 00:00 UTC)),
            open: true,
        };
        // Closed in week one, reopened and closed again in week three: one count, latest close.
        let closed_again = closed(open, datetime!(2026-11-03 00:00 UTC));
        let never = IssueTimes {
            created_at: open,
            closed_at: None,
            open: false,
        };
        let result = derive(&[reopened, closed_again, never], &starts, end);
        let counts: Vec<u32> = result.weeks.iter().map(|w| w.closed).collect();
        assert_eq!(counts, [0, 0, 1]);
        assert_eq!(result.median_lead_secs, Some(33 * 86_400));
    }

    #[test]
    fn a_close_on_a_boundary_belongs_to_the_starting_week() {
        let (starts, end) = weeks();
        let open = datetime!(2026-10-01 00:00 UTC);
        let result = derive(
            &[
                closed(open, starts[1]),
                closed(open, starts[1] - Duration::seconds(1)),
            ],
            &starts,
            end,
        );
        let counts: Vec<u32> = result.weeks.iter().map(|w| w.closed).collect();
        assert_eq!(counts, [1, 1, 0]);
    }

    #[test]
    fn local_week_boundaries_follow_the_zone_and_daylight_saving() {
        // Berlin weeks starting Monday: 26 Oct 2026 begins after the switch from +02:00 to +01:00.
        let starts = [
            datetime!(2026-10-19 00:00 +02:00),
            datetime!(2026-10-26 00:00 +01:00),
        ];
        let end = datetime!(2026-11-02 00:00 +01:00);
        let issues = [
            // Sunday 23:30 in Berlin: still the first week.
            closed(
                datetime!(2026-10-01 00:00 UTC),
                datetime!(2026-10-25 22:30 UTC),
            ),
            // Monday 00:30 in Berlin, though still Sunday in UTC: the second week.
            closed(
                datetime!(2026-10-01 00:00 UTC),
                datetime!(2026-10-25 23:30 UTC),
            ),
            // A timestamp with its own offset compares by instant: exactly the boundary.
            closed(
                datetime!(2026-10-01 00:00 UTC),
                datetime!(2026-10-26 08:00 +09:00),
            ),
        ];
        let result = derive(&issues, &starts, end);
        let counts: Vec<u32> = result.weeks.iter().map(|w| w.closed).collect();
        assert_eq!(counts, [1, 2]);
    }

    #[test]
    fn negative_leads_from_clock_skew_count_as_zero() {
        let (starts, end) = weeks();
        let at = datetime!(2026-10-20 00:00 UTC);
        let result = derive(&[closed(at + Duration::minutes(5), at)], &starts, end);
        assert_eq!(result.median_lead_secs, Some(0));
    }
}
