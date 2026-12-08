//! Release forecast (#2671): when the open issues of a release are likely done, from how many
//! issues the repository really closed per day in the last weeks.
//!
//! With agents working in parallel, the time one issue takes says little about the finish date;
//! the repository's throughput does. The forecast samples the daily closes of the last
//! [`WINDOW_DAYS`] days (outliers dampened to the 5th and 95th percentile) in [`RUNS`] runs until
//! the release's open issues are used up, and names the 10th, 50th and 90th percentile of the
//! days that took: a range that holds in 80 % of the runs, never a single exact date. The runs use
//! a fixed seed, so the same history always gives the same range.
//!
//! No date while the history is too short ([`MIN_HISTORY_DAYS`] days, [`MIN_CLOSED`] closed issues
//! in the window) or nothing was closed, and a warning instead of a date while the release grows
//! faster than it shrinks (more issues joined it than were closed in it over the last
//! [`GROWTH_DAYS`] days). Pure: the read model gathers the times (`docs/metrics.md`, "Release
//! forecast").

use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime};

/// Days of throughput the forecast samples.
pub const WINDOW_DAYS: u32 = 28;
/// Fewer days of history than this give no date.
pub const MIN_HISTORY_DAYS: u32 = 14;
/// Fewer issues closed in the window than this give no date.
pub const MIN_CLOSED: u32 = 20;
/// Days over which the release's growth is compared with its closes.
pub const GROWTH_DAYS: u32 = 14;
/// Simulated runs.
pub const RUNS: usize = 2_000;
/// A release not done within this many days in most runs has no end in sight.
pub const HORIZON_DAYS: u32 = 365;
/// The runs' seed: the same history gives the same range.
const SEED: u64 = 2671;

/// What the release view says about when a release is likely done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Forecast {
    /// Too little history for a date: `days` of history (at most [`WINDOW_DAYS`]) and `closed`
    /// issues closed in them.
    TooLittleHistory { days: u32, closed: u32 },
    /// Nothing was closed in the last `days` days.
    NoThroughput { days: u32 },
    /// In the last [`GROWTH_DAYS`] days `added` issues joined the release and `closed` of its
    /// issues were closed: it grows faster than it shrinks; `remaining` are open.
    Growing {
        added: u32,
        closed: u32,
        remaining: u32,
    },
    /// At this pace the `remaining` issues take longer than [`HORIZON_DAYS`] days; `closed` in
    /// the last `days` days.
    NotInSight {
        remaining: u32,
        closed: u32,
        days: u32,
    },
    /// Likely done between `earliest` and `latest` (80 % of the runs), most likely by `likely`
    /// (`YYYY-MM-DD`, this machine's calendar), from `closed` issues closed in the last `days`
    /// days and `remaining` open ones.
    Range {
        earliest: String,
        likely: String,
        latest: String,
        remaining: u32,
        closed: u32,
        days: u32,
    },
}

/// What the forecast of one release reads.
#[derive(Debug, Clone, Copy)]
pub struct Basis<'a> {
    /// When each closed issue of the repository was closed (any issue, not only the release's).
    pub closed_at: &'a [OffsetDateTime],
    /// When the repository's oldest issue was opened: where its history starts.
    pub first_at: Option<OffsetDateTime>,
    /// Open issues the release still waits for (for a later release including those of the
    /// releases before it).
    pub remaining: u32,
    /// Issues of the release opened in the last [`GROWTH_DAYS`] days.
    pub added: u32,
    /// Issues of the release closed in the last [`GROWTH_DAYS`] days.
    pub closed: u32,
}

/// The forecast of one release at `now`, `today` being this machine's date then; `None` when
/// nothing is open any more.
#[must_use]
pub fn forecast(basis: &Basis<'_>, now: OffsetDateTime, today: Date) -> Option<Forecast> {
    if basis.remaining == 0 {
        return None;
    }
    let history = basis.first_at.map_or(0, |first| {
        u32::try_from((now - first).whole_days().max(0)).unwrap_or(u32::MAX)
    });
    let days = history.min(WINDOW_DAYS);
    let daily = daily_closed(basis.closed_at, now, days);
    let closed: u32 = daily.iter().sum();
    if history < MIN_HISTORY_DAYS || (closed > 0 && closed < MIN_CLOSED) {
        return Some(Forecast::TooLittleHistory { days, closed });
    }
    if closed == 0 {
        return Some(Forecast::NoThroughput { days });
    }
    if basis.added > basis.closed {
        return Some(Forecast::Growing {
            added: basis.added,
            closed: basis.closed,
            remaining: basis.remaining,
        });
    }
    let runs = simulate(&dampened(&daily), basis.remaining);
    let at = |share: usize| runs[(runs.len() - 1) * share / 100];
    let (earliest, likely, latest) = (at(10), at(50), at(90));
    if latest > HORIZON_DAYS {
        return Some(Forecast::NotInSight {
            remaining: basis.remaining,
            closed,
            days,
        });
    }
    let date = |d: u32| (today + Duration::days(i64::from(d))).to_string();
    Some(Forecast::Range {
        earliest: date(earliest),
        likely: date(likely),
        latest: date(latest),
        remaining: basis.remaining,
        closed,
        days,
    })
}

/// Issues closed in each of the last `days` 24-hour spans before `now`, oldest first.
fn daily_closed(closed_at: &[OffsetDateTime], now: OffsetDateTime, days: u32) -> Vec<u32> {
    let mut daily = vec![0; days as usize];
    for at in closed_at.iter().filter(|at| **at < now) {
        let ago = (now - *at).whole_days();
        if let Ok(ago) = usize::try_from(ago)
            && ago < daily.len()
        {
            let index = daily.len() - 1 - ago;
            daily[index] += 1;
        }
    }
    daily
}

/// The daily closes with outliers clamped to the 5th and 95th percentile (nearest rank), so one
/// cleanup day does not carry the forecast; the raw values when that would leave nothing (most
/// days without a close).
fn dampened(daily: &[u32]) -> Vec<u32> {
    let mut sorted = daily.to_vec();
    sorted.sort_unstable();
    let rank = |share: usize| sorted[(sorted.len() * share).div_ceil(100).max(1) - 1];
    let (low, high) = (rank(5), rank(95));
    let clamped: Vec<u32> = daily.iter().map(|d| (*d).clamp(low, high)).collect();
    if clamped.iter().all(|d| *d == 0) {
        daily.to_vec()
    } else {
        clamped
    }
}

/// Days each of the [`RUNS`] runs needs to close `remaining` issues, drawing a day of `daily` at
/// random for each day; [`HORIZON_DAYS`] + 1 for a run that is not done by then. Sorted.
fn simulate(daily: &[u32], remaining: u32) -> Vec<u32> {
    let mut rng = SplitMix(SEED);
    let mut runs: Vec<u32> = (0..RUNS)
        .map(|_| {
            let mut left = remaining;
            let mut days = 0;
            while left > 0 && days <= HORIZON_DAYS {
                let pick = rng.below(daily.len());
                left = left.saturating_sub(daily[pick]);
                days += 1;
            }
            days
        })
        .collect();
    runs.sort_unstable();
    runs
}

/// A small seeded generator (SplitMix64): reproducible draws, no dependency.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A draw in `0..n` (`n` > 0).
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap_or(0)
    }
}

/// When an issue of the repository was opened and, once closed, when it was closed.
pub type Times = std::collections::BTreeMap<u64, (OffsetDateTime, Option<OffsetDateTime>)>;

/// Sets the forecast of each of a repository's open `releases` (planning order, the next one
/// first) from its issues' `times`.
///
/// A release waits for its open issues of this repository, dependencies included, and for those
/// of the releases before it: the work goes in that order, so a later release's forecast counts
/// them together. Whether it grows compares its members (no dependency) opened in the last
/// [`GROWTH_DAYS`] days with those closed then.
pub fn set_forecasts(
    releases: &mut [super::release::PlannedRelease],
    times: &Times,
    now: OffsetDateTime,
    today: Date,
) {
    use super::release::{Reason, State};
    let closed_at: Vec<OffsetDateTime> = times.values().filter_map(|(_, closed)| *closed).collect();
    let first_at = times.values().map(|(opened, _)| *opened).min();
    let recent =
        |at: OffsetDateTime| now - at <= Duration::days(i64::from(GROWTH_DAYS)) && at <= now;
    let mut waiting = std::collections::BTreeSet::new();
    for release in releases {
        let own = release.items.iter().filter(|i| i.repo.is_none());
        let mut added = 0;
        let mut closed = 0;
        for item in own {
            if matches!(item.state, State::Open | State::InProgress) {
                waiting.insert(item.number);
            }
            if item.reason == Reason::Dependency {
                continue;
            }
            if let Some((opened, shut)) = times.get(&item.number) {
                added += u32::from(recent(*opened));
                closed += u32::from(shut.is_some_and(recent));
            }
        }
        let left = release
            .items
            .iter()
            .any(|i| i.repo.is_none() && matches!(i.state, State::Open | State::InProgress));
        let basis = Basis {
            closed_at: &closed_at,
            first_at,
            remaining: u32::try_from(waiting.len()).unwrap_or(u32::MAX),
            added,
            closed,
        };
        release.forecast = if left {
            forecast(&basis, now, today)
        } else {
            None
        };
    }
}

#[cfg(test)]
mod tests {
    use super::super::release::{Item, PlannedRelease, Reason, State};
    use super::*;
    use time::macros::{date, datetime};

    const NOW: OffsetDateTime = datetime!(2026-12-01 12:00 UTC);
    const TODAY: Date = date!(2026 - 12 - 01);

    /// `per_day` closes on each of the last `days` days.
    fn steady(per_day: u32, days: i64) -> Vec<OffsetDateTime> {
        (0..days)
            .flat_map(|d| (0..per_day).map(move |_| NOW - Duration::days(d) - Duration::hours(1)))
            .collect()
    }

    fn basis(closed_at: &[OffsetDateTime], history: i64, remaining: u32) -> Basis<'_> {
        Basis {
            closed_at,
            first_at: Some(NOW - Duration::days(history)),
            remaining,
            added: 0,
            closed: 0,
        }
    }

    #[test]
    fn a_steady_pace_gives_one_date() {
        // Two closes a day: 20 open issues take ten days in every run.
        let closed = steady(2, 40);
        let got = forecast(&basis(&closed, 60, 20), NOW, TODAY);
        assert_eq!(
            got,
            Some(Forecast::Range {
                earliest: "2026-12-11".into(),
                likely: "2026-12-11".into(),
                latest: "2026-12-11".into(),
                remaining: 20,
                closed: 56,
                days: 28,
            })
        );
    }

    #[test]
    fn an_uneven_pace_gives_an_ordered_range_that_repeats() {
        // Bursts: 6 closes every third day, nothing in between (2 a day on average).
        let closed: Vec<OffsetDateTime> = (0..28)
            .filter(|d| d % 3 == 0)
            .flat_map(|d| (0..6).map(move |_| NOW - Duration::days(d) - Duration::hours(2)))
            .collect();
        let b = basis(&closed, 90, 40);
        let Some(Forecast::Range {
            earliest,
            likely,
            latest,
            ..
        }) = forecast(&b, NOW, TODAY)
        else {
            panic!("no range");
        };
        assert!(
            earliest <= likely && likely <= latest,
            "{earliest} {likely} {latest}"
        );
        assert!(earliest < latest, "a spread pace gives a spread range");
        // Around 20 days at 2 a day; the range holds it.
        assert!(earliest.as_str() <= "2026-12-21" && latest.as_str() >= "2026-12-21");
        assert_eq!(forecast(&b, NOW, TODAY), forecast(&b, NOW, TODAY));
    }

    #[test]
    fn too_little_history_gives_no_date() {
        let closed = steady(3, 10);
        assert_eq!(
            forecast(&basis(&closed, 10, 5), NOW, TODAY),
            Some(Forecast::TooLittleHistory {
                days: 10,
                closed: 30
            })
        );
        let few = steady(1, 5);
        assert_eq!(
            forecast(&basis(&few, 200, 5), NOW, TODAY),
            Some(Forecast::TooLittleHistory {
                days: 28,
                closed: 5
            })
        );
        let none = Basis {
            first_at: None,
            ..basis(&few, 0, 5)
        };
        assert_eq!(
            forecast(&none, NOW, TODAY),
            Some(Forecast::TooLittleHistory { days: 0, closed: 0 })
        );
    }

    #[test]
    fn no_throughput_gives_no_date() {
        // Closed long ago only: nothing in the window.
        let old = vec![NOW - Duration::days(40); 50];
        assert_eq!(
            forecast(&basis(&old, 100, 5), NOW, TODAY),
            Some(Forecast::NoThroughput { days: 28 })
        );
    }

    #[test]
    fn a_growing_release_warns_instead_of_a_date() {
        let closed = steady(2, 28);
        let b = Basis {
            added: 12,
            closed: 4,
            ..basis(&closed, 60, 30)
        };
        assert_eq!(
            forecast(&b, NOW, TODAY),
            Some(Forecast::Growing {
                added: 12,
                closed: 4,
                remaining: 30
            })
        );
        let even = Basis {
            added: 4,
            closed: 4,
            ..b
        };
        assert!(matches!(
            forecast(&even, NOW, TODAY),
            Some(Forecast::Range { .. })
        ));
    }

    #[test]
    fn a_pace_far_too_slow_has_no_end_in_sight() {
        let closed: Vec<OffsetDateTime> = (0..21)
            .map(|d| NOW - Duration::days(d) - Duration::hours(1))
            .collect();
        assert_eq!(
            forecast(&basis(&closed, 60, 5_000), NOW, TODAY),
            Some(Forecast::NotInSight {
                remaining: 5_000,
                closed: 21,
                days: 28
            })
        );
    }

    #[test]
    fn nothing_open_gives_no_forecast() {
        let closed = steady(2, 28);
        assert_eq!(forecast(&basis(&closed, 60, 0), NOW, TODAY), None);
    }

    #[test]
    fn closes_fall_into_their_day_of_the_window() {
        let at = [
            NOW - Duration::hours(1),
            NOW - Duration::days(27) - Duration::hours(23),
            NOW - Duration::days(28),
            NOW + Duration::hours(1),
        ];
        let daily = daily_closed(&at, NOW, 28);
        assert_eq!(daily.len(), 28);
        assert_eq!((daily[0], daily[27], daily.iter().sum::<u32>()), (1, 1, 2));
    }

    #[test]
    fn a_cleanup_day_is_dampened() {
        let mut daily = vec![1; 27];
        daily.push(50);
        assert_eq!(dampened(&daily), vec![1; 28]);
        // Mostly idle days: clamping would leave nothing, so the raw values stay.
        let mut idle = vec![0; 27];
        idle.push(40);
        assert_eq!(dampened(&idle), idle);
    }

    fn item(number: u64, state: State, reason: Reason) -> Item {
        Item {
            number,
            title: String::new(),
            html_url: String::new(),
            state,
            reason,
            blockers: Vec::new(),
            late_blockers: Default::default(),
            via: None,
            repo: None,
            labels: Vec::new(),
            queue: None,
        }
    }

    fn release(id: u64, items: Vec<Item>) -> PlannedRelease {
        PlannedRelease {
            id,
            title: format!("1.{id}.0"),
            due: None,
            next: id == 1,
            items,
            forecast: None,
        }
    }

    #[test]
    fn a_later_release_waits_for_the_ones_before_it() {
        let old = NOW - Duration::days(100);
        let mut times = Times::new();
        // 56 closes over the window (issues 100..156), two a day.
        for (n, at) in (100..).zip(steady(2, 28)) {
            times.insert(n, (old, Some(at)));
        }
        for n in 1..=12 {
            times.insert(n, (old, None));
        }
        let mut foreign = item(11, State::Open, Reason::Dependency);
        foreign.repo = Some("o/lib".into());
        let mut releases = vec![
            release(
                1,
                vec![
                    item(1, State::Open, Reason::Milestone),
                    item(2, State::InProgress, Reason::Label),
                    item(3, State::Open, Reason::Dependency),
                    item(4, State::Merged, Reason::Milestone),
                    foreign,
                ],
            ),
            release(
                2,
                vec![
                    item(3, State::Open, Reason::Milestone),
                    item(5, State::Open, Reason::Milestone),
                ],
            ),
            release(3, vec![item(6, State::Closed, Reason::Milestone)]),
        ];
        set_forecasts(&mut releases, &times, NOW, TODAY);
        let remaining = |r: &PlannedRelease| match &r.forecast {
            Some(Forecast::Range { remaining, .. }) => Some(*remaining),
            other => panic!("{other:?}"),
        };
        // 1, 2 and the dependency 3; the other repository's issue is not this pace's work.
        assert_eq!(remaining(&releases[0]), Some(3));
        // Then 5 (3 counted once).
        assert_eq!(remaining(&releases[1]), Some(4));
        assert_eq!(releases[2].forecast, None);
    }

    #[test]
    fn growth_counts_the_members_opened_and_closed_lately() {
        let old = NOW - Duration::days(100);
        let fresh = NOW - Duration::days(3);
        let mut times = Times::new();
        for (n, at) in (100..).zip(steady(2, 28)) {
            times.insert(n, (old, Some(at)));
        }
        times.insert(1, (fresh, None));
        times.insert(2, (fresh, None));
        times.insert(3, (fresh, None)); // a dependency: not a member
        times.insert(4, (old, Some(fresh)));
        let mut releases = vec![release(
            1,
            vec![
                item(1, State::Open, Reason::Milestone),
                item(2, State::Open, Reason::Label),
                item(3, State::Open, Reason::Dependency),
                item(4, State::Merged, Reason::Milestone),
            ],
        )];
        set_forecasts(&mut releases, &times, NOW, TODAY);
        assert_eq!(
            releases[0].forecast,
            Some(Forecast::Growing {
                added: 2,
                closed: 1,
                remaining: 3
            })
        );
    }
}
