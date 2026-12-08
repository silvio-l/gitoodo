//! Scheduler core: when a job is due, what happens after a run, and what survives a restart.
//!
//! * [`Schedule`] is an interval (optionally inside a daily window that may cross midnight), a
//!   fixed daily time, or a 5-field cron expression (expert input only).
//! * [`next_run`] is pure: the next fire time strictly after `after` in the fixed UTC offset the
//!   caller passes. The caller resolves the offset at call time, so DST shifts are picked up on
//!   the next evaluation.
//! * [`SchedulerState`] stores last/next run per job in a JSON file ([`SchedulerState::load`],
//!   [`SchedulerState::save`]). A job seen for the first time is scheduled from now; a run missed
//!   while the service was down fires at most once ([`SchedulerState::due`]) and the following
//!   run is computed from the moment it was recorded, never replayed in bulk.
//! * [`SchedulerState::record_result`] retries a failed run with exponential backoff and reports
//!   the failure once ([`Outcome::GaveUp`] with `report: true`), not once per retry.
//!
//! Time comes in as an argument; [`Clock`] is the injectable source for the service loop.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use time::{Date, Duration, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

/// Name of the state file inside [`crate::paths::state_dir`].
pub const STATE_FILE: &str = "automations.json";

const MINUTES_PER_DAY: u16 = 24 * 60;
/// A cron expression for 29 February needs up to eight years to come around.
const CRON_HORIZON_DAYS: i64 = 366 * 8;

/// Source of "now"; the service uses [`SystemClock`], tests inject their own.
pub trait Clock {
    fn now(&self) -> OffsetDateTime;
}

/// The real wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
}

/// An invalid schedule definition. The `code` and its fields travel to the app, which words the
/// cause in the user's language; the English text is for logs and the command line.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ScheduleError {
    #[error("invalid schedule: time {hour}:{minute} out of range")]
    TimeOutOfRange { hour: u8, minute: u8 },
    #[error("invalid schedule: expected HH:MM, got {got:?}")]
    TimeFormat { got: String },
    #[error("invalid schedule: interval must be at least 1 minute")]
    IntervalZero,
    #[error("invalid schedule: {value:?} is not a number in {min}..={max}")]
    CronNumber { value: String, min: u32, max: u32 },
    #[error("invalid schedule: range {item:?} is reversed")]
    CronReversed { item: String },
    #[error("invalid schedule: cron needs 5 fields, got {count}")]
    CronFields { count: usize },
}

const fn err<T>(error: ScheduleError) -> Result<T, ScheduleError> {
    Err(error)
}

/// A local time of day with minute resolution, written `HH:MM`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TimeOfDay(u16);

impl TimeOfDay {
    /// # Errors
    /// Hour above 23 or minute above 59.
    pub fn new(hour: u8, minute: u8) -> Result<Self, ScheduleError> {
        if hour > 23 || minute > 59 {
            return err(ScheduleError::TimeOutOfRange { hour, minute });
        }
        Ok(Self(u16::from(hour) * 60 + u16::from(minute)))
    }

    const fn minutes(self) -> u16 {
        self.0
    }
}

impl TryFrom<String> for TimeOfDay {
    type Error = ScheduleError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        let Some((h, m)) = s.split_once(':') else {
            return err(ScheduleError::TimeFormat { got: s });
        };
        match (h.parse::<u8>(), m.parse::<u8>()) {
            (Ok(h), Ok(m)) => Self::new(h, m),
            _ => err(ScheduleError::TimeFormat { got: s }),
        }
    }
}

impl From<TimeOfDay> for String {
    fn from(t: TimeOfDay) -> Self {
        format!("{:02}:{:02}", t.0 / 60, t.0 % 60)
    }
}

/// Daily window `from` (inclusive) to `to` (exclusive); `to <= from` crosses midnight, equal
/// means the whole day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub from: TimeOfDay,
    pub to: TimeOfDay,
}

impl Window {
    fn length_minutes(self) -> i64 {
        let (f, t) = (self.from.minutes(), self.to.minutes());
        i64::from(if t > f {
            t - f
        } else {
            t + MINUTES_PER_DAY - f
        })
    }

    /// Whether a local time of day (`minutes` since midnight, `0..1440`) falls inside the window.
    #[must_use]
    pub fn contains(self, minutes: u16) -> bool {
        let (f, t) = (self.from.minutes(), self.to.minutes());
        if f == t {
            true
        } else if f < t {
            minutes >= f && minutes < t
        } else {
            minutes >= f || minutes < t
        }
    }
}

/// When a job runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Every `every_minutes`; with a window, slots start at the window start and stop before its
    /// end (22:00-06:00 every 60 runs at 22, 23, ... 05).
    Interval {
        every_minutes: u32,
        window: Option<Window>,
    },
    /// Once a day at a local time.
    Daily { at: TimeOfDay },
    /// Expert input: standard 5-field cron (`minute hour day-of-month month day-of-week`).
    Cron { expr: CronExpr },
}

impl Schedule {
    /// # Errors
    /// An interval of zero minutes.
    pub fn validate(&self) -> Result<(), ScheduleError> {
        match self {
            Self::Interval {
                every_minutes: 0, ..
            } => err(ScheduleError::IntervalZero),
            _ => Ok(()),
        }
    }

    /// Whether `now` (evaluated in `offset`) falls inside this schedule's allowed time window.
    /// Non-windowed schedules (daily, cron, plain intervals) have no forbidden hours and always
    /// return `true`, so a run missed while the machine was off catches up once on wake/startup.
    #[must_use]
    pub fn allows(&self, now: OffsetDateTime, offset: UtcOffset) -> bool {
        match self {
            Self::Interval {
                window: Some(w), ..
            } => {
                let local = now.to_offset(offset);
                let minutes = u16::from(local.hour()) * 60 + u16::from(local.minute());
                w.contains(minutes)
            }
            _ => true,
        }
    }
}

/// A parsed 5-field cron expression: lists, ranges, steps and `*`; no names, no `@` shortcuts.
/// Day-of-month and day-of-week combine with OR when both are restricted (as in Vixie cron).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CronExpr {
    source: String,
    minute: u64,
    hour: u32,
    dom: u32,
    month: u16,
    dow: u8,
    dom_star: bool,
    dow_star: bool,
}

impl fmt::Debug for CronExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CronExpr({:?})", self.source)
    }
}

impl From<CronExpr> for String {
    fn from(c: CronExpr) -> Self {
        c.source
    }
}

impl TryFrom<String> for CronExpr {
    type Error = ScheduleError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s)
    }
}

fn parse_num(s: &str, min: u32, max: u32) -> Result<u32, ScheduleError> {
    match s.parse::<u32>() {
        Ok(n) if (min..=max).contains(&n) => Ok(n),
        _ => err(ScheduleError::CronNumber {
            value: s.to_owned(),
            min,
            max,
        }),
    }
}

/// One cron field as a bit mask (bit n = value n set).
fn parse_field(field: &str, min: u32, max: u32) -> Result<u64, ScheduleError> {
    let mut mask = 0u64;
    for item in field.split(',') {
        let (range, step) = match item.split_once('/') {
            Some((r, s)) => (r, parse_num(s, 1, max)?),
            None => (item, 1),
        };
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (parse_num(a, min, max)?, parse_num(b, min, max)?)
        } else {
            let n = parse_num(range, min, max)?;
            (n, if item.contains('/') { max } else { n })
        };
        if lo > hi {
            return err(ScheduleError::CronReversed {
                item: item.to_owned(),
            });
        }
        let mut v = lo;
        while v <= hi {
            mask |= 1 << v;
            v += step;
        }
    }
    Ok(mask)
}

impl CronExpr {
    /// # Errors
    /// Not exactly five fields, or a field out of range or malformed.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "each mask is bounded by its field range"
    )]
    pub fn parse(expr: &str) -> Result<Self, ScheduleError> {
        let f: Vec<&str> = expr.split_whitespace().collect();
        let [minute, hour, dom, month, dow] = f[..] else {
            return err(ScheduleError::CronFields { count: f.len() });
        };
        let mut dow_mask = parse_field(dow, 0, 7)?;
        if dow_mask & (1 << 7) != 0 {
            dow_mask = (dow_mask | 1) & !(1 << 7);
        }
        Ok(Self {
            source: f.join(" "),
            minute: parse_field(minute, 0, 59)?,
            hour: parse_field(hour, 0, 23)? as u32,
            dom: parse_field(dom, 1, 31)? as u32,
            month: parse_field(month, 1, 12)? as u16,
            dow: dow_mask as u8,
            dom_star: dom.starts_with('*'),
            dow_star: dow.starts_with('*'),
        })
    }

    fn matches_day(&self, d: Date) -> bool {
        if self.month & (1 << u8::from(d.month())) == 0 {
            return false;
        }
        let dom = self.dom & (1 << d.day()) != 0;
        let dow = self.dow & (1 << d.weekday().number_days_from_sunday()) != 0;
        match (self.dom_star, self.dow_star) {
            (false, false) => dom || dow,
            (false, true) => dom,
            (true, false) => dow,
            (true, true) => true,
        }
    }

    /// First time of day on a matching day that is `> floor` (minutes since midnight, `None` =
    /// no lower bound).
    fn first_time(&self, floor: Option<u16>) -> Option<Time> {
        (0..MINUTES_PER_DAY)
            .filter(|m| floor.is_none_or(|f| *m > f))
            .find(|m| self.hour & (1 << (m / 60)) != 0 && self.minute & (1 << (m % 60)) != 0)
            .and_then(time_of)
    }
}

fn time_of(minutes: u16) -> Option<Time> {
    Time::from_hms(
        u8::try_from(minutes / 60).ok()?,
        u8::try_from(minutes % 60).ok()?,
        0,
    )
    .ok()
}

fn at(date: Date, minutes: u16, offset: UtcOffset) -> Option<OffsetDateTime> {
    Some(PrimitiveDateTime::new(date, time_of(minutes)?).assume_offset(offset))
}

fn day_after(date: Date, days: i64) -> Option<Date> {
    date.checked_add(Duration::days(days))
}

fn interval_next(
    after: OffsetDateTime,
    offset: UtcOffset,
    every: u32,
    window: Option<Window>,
) -> Option<OffsetDateTime> {
    let step = Duration::minutes(i64::from(every));
    let Some(w) = window else {
        return after.checked_add(step);
    };
    let len = w.length_minutes();
    let today = after.to_offset(offset).date();
    // A window that started yesterday can still be open, so look one day back.
    for back in [-1, 0, 1] {
        let start = at(day_after(today, back)?, w.from.minutes(), offset)?;
        let k = if after < start {
            0
        } else {
            (after - start).whole_minutes() / i64::from(every) + 1
        };
        if k * i64::from(every) < len {
            return start.checked_add(step * i32::try_from(k).ok()?);
        }
    }
    None
}

fn daily_next(after: OffsetDateTime, offset: UtcOffset, t: TimeOfDay) -> Option<OffsetDateTime> {
    let today = after.to_offset(offset).date();
    [0, 1]
        .into_iter()
        .filter_map(|d| at(day_after(today, d)?, t.minutes(), offset))
        .find(|c| *c > after)
}

fn cron_next(after: OffsetDateTime, offset: UtcOffset, c: &CronExpr) -> Option<OffsetDateTime> {
    let local = after.to_offset(offset);
    let after_minutes = u16::from(local.hour()) * 60 + u16::from(local.minute());
    for d in 0..=CRON_HORIZON_DAYS {
        let date = day_after(local.date(), d)?;
        if !c.matches_day(date) {
            continue;
        }
        let floor = (d == 0).then_some(after_minutes);
        if let Some(t) = c.first_time(floor) {
            return Some(PrimitiveDateTime::new(date, t).assume_offset(offset));
        }
    }
    None
}

/// The next fire time strictly after `after`, evaluated in `offset`. `None` for an invalid
/// schedule or a cron expression that never matches (e.g. 31 February).
#[must_use]
pub fn next_run(
    schedule: &Schedule,
    after: OffsetDateTime,
    offset: UtcOffset,
) -> Option<OffsetDateTime> {
    match schedule {
        Schedule::Interval {
            every_minutes,
            window,
        } if *every_minutes > 0 => interval_next(after, offset, *every_minutes, *window),
        Schedule::Interval { .. } => None,
        Schedule::Daily { at } => daily_next(after, offset, *at),
        Schedule::Cron { expr } => cron_next(after, offset, expr),
    }
}

/// A scheduled job as the service loop sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub schedule: Schedule,
}

/// Retry policy for failed runs: `base_secs * 2^(attempt-1)`, capped, at most `max_retries`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub base_secs: i64,
    pub cap_secs: i64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            base_secs: 60,
            cap_secs: 3600,
        }
    }
}

impl RetryPolicy {
    fn delay(self, attempt: u32) -> i64 {
        let factor = 1i64
            .checked_shl(attempt.saturating_sub(1))
            .unwrap_or(i64::MAX);
        self.base_secs.saturating_mul(factor).min(self.cap_secs)
    }
}

/// Persisted state of one job; times are Unix seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobState {
    pub last_run: Option<i64>,
    pub next_run: Option<i64>,
    /// Pending retry; takes precedence over `next_run`.
    pub retry_at: Option<i64>,
    /// Failed attempts since the last success or give-up.
    pub attempts: u32,
    /// The current failure streak was already reported; cleared by a success.
    pub failure_reported: bool,
    /// Schedule `next_run` was computed from; a different schedule resets `next_run`.
    /// `None` in state files written before this field existed (kept until seen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
}

/// What [`SchedulerState::record_result`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    /// Failed, will run again at the given Unix time; nothing to report yet.
    Retry {
        at: i64,
    },
    /// Retries exhausted; the job waits for its next regular slot. `report` is true only for the
    /// first give-up of a failure streak.
    GaveUp {
        report: bool,
    },
}

/// Per-job state of the scheduler, persisted as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchedulerState {
    pub jobs: BTreeMap<String, JobState>,
}

fn unix(t: Option<OffsetDateTime>) -> Option<i64> {
    t.map(OffsetDateTime::unix_timestamp)
}

impl SchedulerState {
    /// Reads the state; a missing or unreadable file yields an empty state (volatile data).
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes the state atomically (temp file, then rename).
    ///
    /// # Errors
    /// The folder or file cannot be written.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(io::Error::other)?,
        )?;
        std::fs::rename(&tmp, path)
    }

    /// Ids of the jobs due at `now`, at most once each. A job without state is scheduled from
    /// `now` and not run; state of jobs no longer in `jobs` is dropped. Editing a job's schedule
    /// recomputes `next_run`; an overdue windowed interval outside its window advances to the next
    /// window instead of firing outside it.
    pub fn due(&mut self, jobs: &[Job], now: OffsetDateTime, offset: UtcOffset) -> Vec<String> {
        self.jobs.retain(|id, _| jobs.iter().any(|j| &j.id == id));
        let now_s = now.unix_timestamp();
        let mut due = Vec::new();
        for job in jobs {
            let st = self.jobs.entry(job.id.clone()).or_default();
            match &st.schedule {
                Some(prev) if prev != &job.schedule => {
                    st.schedule = Some(job.schedule.clone());
                    st.next_run = unix(next_run(&job.schedule, now, offset));
                    st.retry_at = None;
                    st.attempts = 0;
                }
                None => {
                    st.schedule = Some(job.schedule.clone());
                }
                Some(_) => {}
            }
            if st.next_run.is_none() {
                st.next_run = unix(next_run(&job.schedule, now, offset));
            }
            let ready = match st.retry_at {
                Some(at) if at <= now_s => {
                    if job.schedule.allows(now, offset) {
                        true
                    } else {
                        st.retry_at = None;
                        st.attempts = 0;
                        st.next_run = unix(next_run(&job.schedule, now, offset));
                        false
                    }
                }
                Some(_) => false,
                None => match st.next_run {
                    Some(n) if n <= now_s => {
                        if job.schedule.allows(now, offset) {
                            true
                        } else {
                            st.next_run = unix(next_run(&job.schedule, now, offset));
                            false
                        }
                    }
                    _ => false,
                },
            };
            if ready {
                due.push(job.id.clone());
            }
        }
        due
    }

    /// Records the result of a run that finished at `now` and decides what follows. The next
    /// regular slot is computed from `now`, so runs missed during downtime or a long run are
    /// skipped, not replayed.
    pub fn record_result(
        &mut self,
        job: &Job,
        now: OffsetDateTime,
        offset: UtcOffset,
        ok: bool,
        policy: RetryPolicy,
    ) -> Outcome {
        let st = self.jobs.entry(job.id.clone()).or_default();
        let next = unix(next_run(&job.schedule, now, offset));
        if ok {
            *st = JobState {
                last_run: Some(now.unix_timestamp()),
                next_run: next,
                schedule: Some(job.schedule.clone()),
                ..JobState::default()
            };
            return Outcome::Succeeded;
        }
        st.schedule = Some(job.schedule.clone());
        st.attempts += 1;
        if st.attempts <= policy.max_retries {
            let at = now.unix_timestamp() + policy.delay(st.attempts);
            st.retry_at = Some(at);
            return Outcome::Retry { at };
        }
        let report = !st.failure_reported;
        st.failure_reported = true;
        st.attempts = 0;
        st.retry_at = None;
        st.last_run = Some(now.unix_timestamp());
        st.next_run = next;
        Outcome::GaveUp { report }
    }

    /// Next planned fire time of a job (retry or regular slot).
    #[must_use]
    pub fn next_at(&self, id: &str) -> Option<OffsetDateTime> {
        let st = self.jobs.get(id)?;
        OffsetDateTime::from_unix_timestamp(st.retry_at.or(st.next_run)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use time::macros::{datetime, offset};

    use super::*;

    struct FakeClock(Cell<OffsetDateTime>);
    impl Clock for FakeClock {
        fn now(&self) -> OffsetDateTime {
            self.0.get()
        }
    }

    fn tod(s: &str) -> TimeOfDay {
        TimeOfDay::try_from(s.to_string()).unwrap()
    }

    fn cron(s: &str) -> Schedule {
        Schedule::Cron {
            expr: CronExpr::parse(s).unwrap(),
        }
    }

    fn night(every: u32) -> Schedule {
        Schedule::Interval {
            every_minutes: every,
            window: Some(Window {
                from: tod("22:00"),
                to: tod("06:00"),
            }),
        }
    }

    type Case = (
        &'static str,
        Schedule,
        OffsetDateTime,
        UtcOffset,
        Option<OffsetDateTime>,
    );

    fn check(cases: Vec<Case>) {
        for (name, schedule, after, off, want) in cases {
            assert_eq!(next_run(&schedule, after, off), want, "{name}");
        }
    }

    #[test]
    fn next_run_window() {
        let utc = offset!(UTC);
        let day = Schedule::Interval {
            every_minutes: 30,
            window: Some(Window {
                from: tod("09:00"),
                to: tod("10:00"),
            }),
        };
        let cases: Vec<Case> = vec![
            (
                "window: before start",
                night(60),
                datetime!(2026-11-12 12:00 UTC),
                utc,
                Some(datetime!(2026-11-12 22:00 UTC)),
            ),
            (
                "window: inside, evening",
                night(60),
                datetime!(2026-11-12 22:30 UTC),
                utc,
                Some(datetime!(2026-11-12 23:00 UTC)),
            ),
            (
                "window: crosses midnight",
                night(60),
                datetime!(2026-11-12 23:30 UTC),
                utc,
                Some(datetime!(2026-11-13 00:00 UTC)),
            ),
            (
                "window: morning of the window that began yesterday",
                night(60),
                datetime!(2026-11-13 03:10 UTC),
                utc,
                Some(datetime!(2026-11-13 04:00 UTC)),
            ),
            (
                "window: last slot, end exclusive",
                night(60),
                datetime!(2026-11-13 05:00 UTC),
                utc,
                Some(datetime!(2026-11-13 22:00 UTC)),
            ),
            (
                "window: on a slot is strictly after",
                night(60),
                datetime!(2026-11-12 22:00 UTC),
                utc,
                Some(datetime!(2026-11-12 23:00 UTC)),
            ),
            (
                "window: local offset",
                night(60),
                datetime!(2026-11-12 20:30 UTC),
                offset!(+2),
                Some(datetime!(2026-11-12 21:00 UTC)),
            ),
            (
                "window: same-day window",
                day,
                datetime!(2026-11-12 09:30 UTC),
                utc,
                Some(datetime!(2026-11-13 09:00 UTC)),
            ),
            (
                "interval without window",
                Schedule::Interval {
                    every_minutes: 15,
                    window: None,
                },
                datetime!(2026-11-12 09:31 UTC),
                utc,
                Some(datetime!(2026-11-12 09:46 UTC)),
            ),
        ];
        check(cases);
    }

    #[test]
    fn next_run_daily_and_interval() {
        let utc = offset!(UTC);
        let cases: Vec<Case> = vec![
            (
                "daily: later today",
                Schedule::Daily { at: tod("08:15") },
                datetime!(2026-11-12 07:00 UTC),
                utc,
                Some(datetime!(2026-11-12 08:15 UTC)),
            ),
            (
                "daily: passed today",
                Schedule::Daily { at: tod("08:15") },
                datetime!(2026-11-12 08:15 UTC),
                utc,
                Some(datetime!(2026-11-13 08:15 UTC)),
            ),
            (
                "daily: offset moves the day",
                Schedule::Daily { at: tod("01:00") },
                datetime!(2026-11-12 23:30 UTC),
                offset!(+2),
                Some(datetime!(2026-11-13 23:00 UTC)),
            ),
        ];
        check(cases);
    }

    #[test]
    fn next_run_cron() {
        let utc = offset!(UTC);
        let cases: Vec<Case> = vec![
            (
                "cron: every 5 minutes",
                cron("*/5 * * * *"),
                datetime!(2026-11-12 10:03 UTC),
                utc,
                Some(datetime!(2026-11-12 10:05 UTC)),
            ),
            (
                "cron: weekdays Thu to Fri",
                cron("30 9 * * 1-5"),
                datetime!(2026-11-12 10:00 UTC),
                utc,
                Some(datetime!(2026-11-13 09:30 UTC)),
            ),
            (
                "cron: weekdays Fri to Mon",
                cron("30 9 * * 1-5"),
                datetime!(2026-11-13 10:00 UTC),
                utc,
                Some(datetime!(2026-11-16 09:30 UTC)),
            ),
            (
                "cron: Sunday as 7",
                cron("0 0 * * 7"),
                datetime!(2026-11-12 10:00 UTC),
                utc,
                Some(datetime!(2026-11-15 00:00 UTC)),
            ),
            (
                "cron: dom OR dow",
                cron("0 0 13 * 1"),
                datetime!(2026-11-12 10:00 UTC),
                utc,
                Some(datetime!(2026-11-13 00:00 UTC)),
            ),
            (
                "cron: year rollover",
                cron("0 0 1 1 *"),
                datetime!(2026-11-12 10:00 UTC),
                utc,
                Some(datetime!(2027-01-01 00:00 UTC)),
            ),
            (
                "cron: leap day",
                cron("0 0 29 2 *"),
                datetime!(2026-11-12 10:00 UTC),
                utc,
                Some(datetime!(2028-02-29 00:00 UTC)),
            ),
            (
                "cron: never matches",
                cron("0 0 31 2 *"),
                datetime!(2026-11-12 10:00 UTC),
                utc,
                None,
            ),
            (
                "zero interval is invalid",
                Schedule::Interval {
                    every_minutes: 0,
                    window: None,
                },
                datetime!(2026-11-12 10:00 UTC),
                utc,
                None,
            ),
        ];
        check(cases);
    }

    #[test]
    fn cron_parse_table() {
        for bad in [
            "",
            "* * * *",
            "* * * * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "5-1 * * * *",
            "*/0 * * * *",
            "a * * * *",
            "* * * mon *",
        ] {
            assert!(CronExpr::parse(bad).is_err(), "{bad:?}");
        }
        for good in [
            "* * * * *",
            "0,30 8-18/2 * 1,6 0-6",
            "5/15 * * * *",
            "  0   0  * * *  ",
        ] {
            assert!(CronExpr::parse(good).is_ok(), "{good:?}");
        }
        assert_eq!(
            String::from(CronExpr::parse(" 0  0 * * * ").unwrap()),
            "0 0 * * *"
        );
    }

    #[test]
    fn schedule_serde_round_trip_and_rejects_bad_input() {
        for s in [
            night(30),
            cron("*/10 * * * *"),
            Schedule::Daily { at: tod("07:05") },
        ] {
            let json = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<Schedule>(&json).unwrap(), s);
        }
        assert!(serde_json::from_str::<Schedule>(r#"{"kind":"daily","at":"25:00"}"#).is_err());
        assert!(serde_json::from_str::<Schedule>(r#"{"kind":"cron","expr":"* * *"}"#).is_err());
        assert!(
            Schedule::Interval {
                every_minutes: 0,
                window: None
            }
            .validate()
            .is_err()
        );
    }

    fn job(schedule: Schedule) -> Job {
        Job {
            id: "j".into(),
            schedule,
        }
    }

    #[test]
    fn first_sight_is_scheduled_not_run_and_runs_once_when_due() {
        let utc = offset!(UTC);
        let clock = FakeClock(Cell::new(datetime!(2026-11-12 10:00 UTC)));
        let jobs = [job(Schedule::Daily { at: tod("12:00") })];
        let mut st = SchedulerState::default();
        assert!(st.due(&jobs, clock.now(), utc).is_empty());
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-12 12:00 UTC)));
        clock.0.set(datetime!(2026-11-12 12:00 UTC));
        assert_eq!(st.due(&jobs, clock.now(), utc), ["j"]);
        let out = st.record_result(&jobs[0], clock.now(), utc, true, RetryPolicy::default());
        assert_eq!(out, Outcome::Succeeded);
        assert!(st.due(&jobs, clock.now(), utc).is_empty());
        assert_eq!(
            st.jobs["j"].last_run,
            Some(datetime!(2026-11-12 12:00 UTC).unix_timestamp())
        );
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-13 12:00 UTC)));
    }

    #[test]
    fn restart_keeps_state_and_catches_up_only_once() {
        let utc = offset!(UTC);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join(STATE_FILE);
        let jobs = [job(Schedule::Interval {
            every_minutes: 10,
            window: None,
        })];
        let mut st = SchedulerState::default();
        st.due(&jobs, datetime!(2026-11-12 10:00 UTC), utc);
        st.save(&path).unwrap();

        // Service down for three days: hundreds of slots missed, exactly one catch-up run.
        let mut st = SchedulerState::load(&path);
        let now = datetime!(2026-11-15 10:00 UTC);
        assert_eq!(st.due(&jobs, now, utc), ["j"]);
        st.record_result(&jobs[0], now, utc, true, RetryPolicy::default());
        assert!(st.due(&jobs, now, utc).is_empty());
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-15 10:10 UTC)));
        st.save(&path).unwrap();
        assert_eq!(SchedulerState::load(&path), st);
    }

    #[test]
    fn missing_or_corrupt_state_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        assert_eq!(SchedulerState::load(&path), SchedulerState::default());
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(SchedulerState::load(&path), SchedulerState::default());
    }

    #[test]
    fn failures_back_off_and_are_reported_once() {
        let utc = offset!(UTC);
        let jobs = [job(Schedule::Daily { at: tod("12:00") })];
        let policy = RetryPolicy {
            max_retries: 3,
            base_secs: 60,
            cap_secs: 150,
        };
        let mut st = SchedulerState::default();
        let t0 = datetime!(2026-11-12 12:00 UTC);
        st.due(&jobs, datetime!(2026-11-12 11:00 UTC), utc);
        assert_eq!(st.due(&jobs, t0, utc), ["j"]);

        let mut now = t0;
        for delay in [60, 120, 150] {
            let out = st.record_result(&jobs[0], now, utc, false, policy);
            assert_eq!(
                out,
                Outcome::Retry {
                    at: now.unix_timestamp() + delay
                }
            );
            assert!(
                st.due(&jobs, now, utc).is_empty(),
                "not due before the backoff ends"
            );
            now += Duration::seconds(delay);
            assert_eq!(st.due(&jobs, now, utc), ["j"]);
        }
        let out = st.record_result(&jobs[0], now, utc, false, policy);
        assert_eq!(out, Outcome::GaveUp { report: true });
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-13 12:00 UTC)));

        // The next day fails again: same streak, no second report.
        let day2 = datetime!(2026-11-13 12:00 UTC);
        assert_eq!(st.due(&jobs, day2, utc), ["j"]);
        for _ in 0..3 {
            let out = st.record_result(&jobs[0], day2, utc, false, policy);
            assert!(matches!(out, Outcome::Retry { .. }));
        }
        let out = st.record_result(&jobs[0], day2, utc, false, policy);
        assert_eq!(out, Outcome::GaveUp { report: false });

        // A success ends the streak; a later failure streak is reported again.
        st.record_result(&jobs[0], day2, utc, true, policy);
        for _ in 0..3 {
            st.record_result(&jobs[0], day2, utc, false, policy);
        }
        let out = st.record_result(&jobs[0], day2, utc, false, policy);
        assert_eq!(out, Outcome::GaveUp { report: true });
    }

    #[test]
    fn removed_jobs_lose_their_state() {
        let utc = offset!(UTC);
        let jobs = [job(Schedule::Daily { at: tod("12:00") })];
        let mut st = SchedulerState::default();
        st.due(&jobs, datetime!(2026-11-12 10:00 UTC), utc);
        st.due(&[], datetime!(2026-11-12 10:00 UTC), utc);
        assert!(st.jobs.is_empty());
    }

    #[test]
    fn cron_and_daily_jobs_catch_up_once_after_downtime() {
        let utc = offset!(UTC);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(STATE_FILE);
        let jobs = [
            Job {
                id: "memory-optimization".into(),
                schedule: cron("0 4 * * 1"),
            },
            Job {
                id: "context-optimization".into(),
                schedule: cron("30 4 * * *"),
            },
        ];
        // Friday 11:00: first sight schedules Saturday 04:30 and Monday 04:00, persisted on disk.
        let mut st = SchedulerState::default();
        assert!(
            st.due(&jobs, datetime!(2026-11-27 11:00 UTC), utc)
                .is_empty()
        );
        assert_eq!(
            st.next_at("memory-optimization"),
            Some(datetime!(2026-11-30 04:00 UTC))
        );
        assert_eq!(
            st.next_at("context-optimization"),
            Some(datetime!(2026-11-28 04:30 UTC))
        );
        st.save(&path).unwrap();

        // Machine stays off over the weekend and boots Tuesday 09:15: both missed runs catch up
        // once (never replayed in bulk for Saturday, Sunday, Monday).
        let mut st = SchedulerState::load(&path);
        let tuesday = datetime!(2026-12-01 09:15 UTC);
        assert_eq!(
            st.due(&jobs, tuesday, utc),
            ["memory-optimization", "context-optimization"]
        );
        for j in &jobs {
            st.record_result(j, tuesday, utc, true, RetryPolicy::default());
        }
        assert!(st.due(&jobs, tuesday, utc).is_empty());
        assert_eq!(
            st.next_at("memory-optimization"),
            Some(datetime!(2026-12-07 04:00 UTC))
        );
        assert_eq!(
            st.next_at("context-optimization"),
            Some(datetime!(2026-12-02 04:30 UTC))
        );
    }

    #[test]
    fn windowed_interval_catches_up_only_inside_its_window() {
        let utc = offset!(UTC);
        let jobs = [job(night(60))];
        let mut st = SchedulerState::default();
        // Scheduled for 22:00 today.
        assert!(
            st.due(&jobs, datetime!(2026-11-12 12:00 UTC), utc)
                .is_empty()
        );
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-12 22:00 UTC)));

        // Machine was off all night and turns on at 09:00 (outside 22:00-06:00): do not fire
        // outside the window, advance to tonight's 22:00 instead.
        assert!(
            st.due(&jobs, datetime!(2026-11-13 09:00 UTC), utc)
                .is_empty()
        );
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-13 22:00 UTC)));

        // Machine was off at 22:00..01:00 and turns on at 02:30 (inside 22:00-06:00): catch up
        // once and schedule the next in-window slot (03:00).
        let inside = datetime!(2026-11-14 02:30 UTC);
        assert_eq!(st.due(&jobs, inside, utc), ["j"]);
        st.record_result(&jobs[0], inside, utc, true, RetryPolicy::default());
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-14 03:00 UTC)));

        // An overdue retry that falls outside the window is also deferred to the next window.
        st.jobs.get_mut("j").unwrap().retry_at =
            Some(datetime!(2026-11-14 05:55 UTC).unix_timestamp());
        st.jobs.get_mut("j").unwrap().attempts = 1;
        assert!(
            st.due(&jobs, datetime!(2026-11-14 09:00 UTC), utc)
                .is_empty()
        );
        assert_eq!(st.jobs["j"].retry_at, None);
        assert_eq!(st.jobs["j"].attempts, 0);
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-14 22:00 UTC)));

        // Same-day window 09:00-17:00: inclusive start, exclusive end.
        let day = Window {
            from: tod("09:00"),
            to: tod("17:00"),
        };
        assert!(!day.contains(8 * 60 + 59));
        assert!(day.contains(9 * 60));
        assert!(day.contains(16 * 60 + 59));
        assert!(!day.contains(17 * 60));
        // Equal endpoints mean the whole day.
        let whole = Window {
            from: tod("08:00"),
            to: tod("08:00"),
        };
        assert!(whole.contains(0) && whole.contains(8 * 60) && whole.contains(23 * 60 + 59));
    }

    #[test]
    fn editing_a_schedule_recomputes_next_run_while_legacy_state_keeps_catch_up() {
        let utc = offset!(UTC);
        let weekly = job(cron("0 4 * * 1"));
        let daily = job(Schedule::Daily { at: tod("10:00") });

        // Legacy state file written without `schedule`: pending overdue `next_run` still catches up.
        let mut legacy: SchedulerState = serde_json::from_str(
            r#"{"jobs":{"j":{"last_run":null,"next_run":1795924800,"retry_at":null,"attempts":0,"failure_reported":false}}}"#,
        )
        .unwrap();
        assert_eq!(
            legacy.due(
                std::slice::from_ref(&weekly),
                datetime!(2026-12-01 09:00 UTC),
                utc
            ),
            ["j"]
        );

        // Once the schedule is known, changing it immediately recomputes `next_run` and clears retries.
        let mut st = SchedulerState::default();
        let friday = datetime!(2026-11-27 09:00 UTC);
        assert!(
            st.due(std::slice::from_ref(&weekly), friday, utc)
                .is_empty()
        );
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-30 04:00 UTC)));
        st.jobs.get_mut("j").unwrap().retry_at =
            Some(datetime!(2026-11-27 09:05 UTC).unix_timestamp());
        st.jobs.get_mut("j").unwrap().attempts = 2;

        assert!(st.due(std::slice::from_ref(&daily), friday, utc).is_empty());
        assert_eq!(st.next_at("j"), Some(datetime!(2026-11-27 10:00 UTC)));
        assert_eq!(st.jobs["j"].retry_at, None);
        assert_eq!(st.jobs["j"].attempts, 0);
    }
}
