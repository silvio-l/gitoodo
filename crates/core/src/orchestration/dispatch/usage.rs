//! Claude usage limits of one login (spec 7.7) as pure logic: parsing of the two report shapes
//! (statusLine JSON, OAuth usage endpoint), the tracker with threshold gate, lock and stale
//! marking, and the poll scheduler with backoff. Time is passed in (unix seconds), nothing here
//! touches the network, a clock or a keychain.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// A report older than this is shown as stale and, where unknown usage is not taken as free
/// (Codex by default), takes no new worker: no session and no successful poll for a while. It
/// covers the regular poll interval plus one retry, so a report counts until the next query
/// was due and failed. Shorter than the interval, every agent polled only by the scheduler
/// (Codex) took no new worker for minutes in each interval although it was ready.
pub const STALE_AFTER_SECS: i64 = OAUTH_POLL_SUCCESS_SECS + OAUTH_POLL_MIN_SECS;
/// Lock length after a "limit reached" signal when no reset time is known.
pub const FALLBACK_LOCK_SECS: i64 = 300;
/// How long a report kept from the previous run (#988) still counts as current for the start of
/// new workers, until this run's first own report replaces it. Longer than [`STALE_AFTER_SECS`]
/// so a restart does not stop everything while the first query is on its way, but bounded so an
/// old file never stands in for real values.
pub const SAVED_TRUST_SECS: i64 = 3 * 3600;
/// Longest wait between two usage queries while a login is at its limit: a limit that ends
/// early, or a reset that passed, shows within minutes instead of a full normal interval.
pub const LOCKED_POLL_SECS: i64 = 300;
/// Shortest wait between two usage queries of one login at the limit.
pub const MIN_POLL_SECS: i64 = 60;
/// Shortest wait between a usage query and a check the user asks for ("Check limits now",
/// "Resume now", `gitoodo usage --refresh`): a changed subscription shows at once, a row of
/// clicks asks the source once.
pub const MIN_CHECK_SECS: i64 = 30;
/// OAuth usage endpoint (#759, #2047): its budget is per account and tight, and the main host
/// and every worker machine following its account share it. After a success the next query
/// waits [`OAUTH_POLL_SUCCESS_SECS`]; after a failure [`OAUTH_POLL_MIN_SECS`], doubling up to
/// [`OAUTH_POLL_MAX_BACKOFF_SECS`]; a rate limit never less than after a success.
pub const OAUTH_POLL_MIN_SECS: i64 = 300;
/// Longest back-off of the OAuth usage poll after failures (a longer `Retry-After` still wins).
pub const OAUTH_POLL_MAX_BACKOFF_SECS: i64 = 3600;
/// Wait of the OAuth usage poll after a success.
pub const OAUTH_POLL_SUCCESS_SECS: i64 = 900;
/// Margin after a known reset before the next query, so the source already counts anew.
pub const RESET_GRACE_SECS: i64 = 15;
/// Longest lock taken over from the previous run: a weekly window plus a day. A later end in the
/// cache file is a clock jump or a broken file and is cut back to it.
pub const MAX_SAVED_LOCK_SECS: i64 = 8 * 86_400;
/// Weekly windows kept in the usage history (#484): about half a year.
pub const HISTORY_WEEKS: usize = 26;
/// Two reports whose weekly reset lies this close together speak of the same window: the
/// sources round the reset differently, and it may move a little.
pub const SAME_WINDOW_SECS: i64 = 6 * 3600;
/// Length of the weekly window.
pub const WEEK_SECS: i64 = 7 * 86_400;

/// One usage window: percent used (0 to 100) and when it resets (unix seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub percent: u8,
    pub resets_at: Option<i64>,
}

impl Window {
    /// Percent in effect at `now`: a window whose reset time has passed starts over.
    #[must_use]
    pub fn effective_percent(&self, now: i64) -> u8 {
        match self.resets_at {
            Some(reset) if reset <= now => 0,
            _ => self.percent,
        }
    }
}

/// What one report says: both windows and per-model weekly windows where reported.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    #[serde(default)]
    pub models: BTreeMap<String, Window>,
}

impl Snapshot {
    fn windows(&self) -> impl Iterator<Item = &Window> {
        self.five_hour
            .iter()
            .chain(self.seven_day.iter())
            .chain(self.models.values())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.windows().next().is_none()
    }
}

/// Where the current values came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    StatusLine,
    Oauth,
    CodexAppServer,
    /// Gemini CLI's code-assist quota (#1516).
    GeminiQuota,
    /// Antigravity's own `/usage` (its 5-hour and weekly windows).
    AntigravityUsage,
    StopFailure,
}

/// Why the values are missing or not current: the one short reason the status bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Problem {
    /// No usable login (none, expired or rejected): nothing to fetch until the user signs in.
    NotSignedIn,
    /// The usage source asked to wait; the next attempt is at `until` (unix seconds).
    RateLimited { until: i64 },
    /// The last attempt failed otherwise; the next one is at `retry_at` (unix seconds).
    Failed { retry_at: i64 },
    /// The agent CLI is not installed or not runnable.
    NotInstalled,
    /// The agent reports no usage figures (Gemini CLI without a readable quota, #1516).
    Unsupported,
}

fn percent_of(value: &Value) -> Option<u8> {
    let n = value.as_f64()?;
    if !n.is_finite() {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=100 before the cast"
    )]
    Some(n.round().clamp(0.0, 100.0) as u8)
}

fn time_of(value: &Value) -> Option<i64> {
    if let Some(n) = value.as_i64() {
        return Some(n);
    }
    if let Some(n) = value.as_f64() {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a unix time in seconds fits i64 for finite input"
        )]
        return n.is_finite().then_some(n as i64);
    }
    let text = value.as_str()?;
    time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(time::OffsetDateTime::unix_timestamp)
}

fn window_of(value: &Value, percent_key: &str) -> Option<Window> {
    let percent = percent_of(value.get(percent_key)?)?;
    let resets_at = value.get("resets_at").and_then(time_of);
    Some(Window { percent, resets_at })
}

/// `rate_limits` of the statusLine JSON Claude Code (2.1.80 or newer) writes to the hook's stdin:
/// `{"rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1738425600},"seven_day":{...}}}`.
/// Missing fields are fine; `None` when no window is present at all.
#[must_use]
pub fn parse_status_line(json: &str) -> Option<Snapshot> {
    let root: Value = serde_json::from_str(json).ok()?;
    let limits = root.get("rate_limits")?;
    let mut snap = Snapshot {
        five_hour: limits
            .get("five_hour")
            .and_then(|w| window_of(w, "used_percentage")),
        seven_day: limits
            .get("seven_day")
            .and_then(|w| window_of(w, "used_percentage")),
        models: BTreeMap::new(),
    };
    for (key, value) in limits.as_object()? {
        if let Some(model) = model_key(key)
            && let Some(w) = window_of(value, "used_percentage")
        {
            snap.models.insert(model.to_owned(), w);
        }
    }
    (!snap.is_empty()).then_some(snap)
}

/// `seven_day_<model>` keys carry per-model weekly windows; `seven_day_oauth_apps` is no model.
fn model_key(key: &str) -> Option<&str> {
    key.strip_prefix("seven_day_")
        .filter(|m| !m.is_empty() && *m != "oauth_apps")
}

/// Response of `GET /api/oauth/usage`: `{"five_hour":{"utilization":6.0,"resets_at":"<RFC 3339>"},
/// "seven_day":{...},"seven_day_opus":{...}, ...}`; unknown keys and `null` windows are ignored.
#[must_use]
pub fn parse_oauth_usage(json: &str) -> Option<Snapshot> {
    let root: Value = serde_json::from_str(json).ok()?;
    let object = root.as_object()?;
    let mut snap = Snapshot {
        five_hour: object
            .get("five_hour")
            .and_then(|w| window_of(w, "utilization")),
        seven_day: object
            .get("seven_day")
            .and_then(|w| window_of(w, "utilization")),
        models: BTreeMap::new(),
    };
    for (key, value) in object {
        if let Some(model) = model_key(key)
            && let Some(w) = window_of(value, "utilization")
        {
            snap.models.insert(model.to_owned(), w);
        }
    }
    (!snap.is_empty()).then_some(snap)
}

/// Gate of the push loop for one login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Open,
    /// At or above the threshold in some window: no new workers, running ones continue.
    Throttled,
    /// Limit reached: locked until the reset.
    Locked {
        until: i64,
    },
}

/// Whether a login is at its limit, for the pace of its usage queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitState {
    Free,
    /// Locked or a window full; `reset` is when it is expected to end, when known.
    AtLimit {
        reset: Option<i64>,
    },
}

/// When to ask again after a query at `last`: the `normal` interval while the login is free;
/// at its limit after [`LOCKED_POLL_SECS`] at the latest, or just after a known reset when that
/// comes sooner, never sooner than [`MIN_POLL_SECS`] (a reset that already passed asks then).
#[must_use]
pub fn next_poll_at(last: i64, normal: i64, state: LimitState) -> i64 {
    let LimitState::AtLimit { reset } = state else {
        return last.saturating_add(normal);
    };
    let locked = last.saturating_add(normal.min(LOCKED_POLL_SECS));
    let after_reset = reset.map_or(locked, |r| r.saturating_add(RESET_GRACE_SECS));
    locked
        .min(after_reset)
        .max(last.saturating_add(MIN_POLL_SECS))
}

/// A usage-limit lock: until when no new worker starts and the stopped ones wait. Kept in the
/// cache file ([`UsageCache::locks`]), so a restart keeps waiting for the same reset and still
/// types "continue" when it comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    /// Unix seconds.
    pub until: i64,
    /// The reset time was known; otherwise the lock is a guess and a fresh low report lifts it.
    pub known: bool,
}

/// Worker runs started on one UTC calendar day, for weekly activity of local/unmetered agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayRuns {
    /// Start of the UTC day (unix seconds).
    pub day: i64,
    /// Worker runs started on this day.
    pub runs: u32,
}

/// How many days of per-agent run counts are kept (9 weeks, enough for 8 calendar weeks on any
/// `first_weekday`).
const MAX_RUN_DAYS: usize = 63;

/// Records one worker start at `now` (unix seconds) in `days` (oldest first), trimming beyond
/// [`MAX_RUN_DAYS`].
pub fn note_day_run(days: &mut Vec<DayRuns>, now: i64) {
    let day = now.div_euclid(86_400) * 86_400;
    if let Some(entry) = days.iter_mut().find(|d| d.day == day) {
        entry.runs = entry.runs.saturating_add(1);
    } else {
        days.push(DayRuns { day, runs: 1 });
        days.sort_by_key(|d| d.day);
    }
    let cutoff = day - i64::try_from(MAX_RUN_DAYS).unwrap_or(63) * 86_400;
    days.retain(|d| d.day > cutoff);
}

/// What one login used of one weekly window (#484): the highest weekly percent any report of
/// that window gave. A window without any report has no entry, so a gap stays a gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekUsage {
    /// End of the window (unix seconds); the window covers the [`WEEK_SECS`] before it.
    pub resets_at: i64,
    /// Highest percent reported for the window (0 to 100).
    pub peak: u8,
    /// When the last report of the window came (unix seconds, #1846). The weekly percent counts
    /// from the window's start, so the peak holds the whole use up to this time and misses only
    /// what came after it: the forecast takes a finished week as history only when this lies
    /// late enough in it. `None` for entries written before it was kept: coverage unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<i64>,
}

/// Adds a report of the weekly window to `weeks` (oldest first): a report for a window already
/// held raises its peak, takes the later reset and moves its last report to `now`; one for a
/// new window opens an entry. A window whose reset has passed at `now` is no report of it (the
/// percent belongs to the old window or is void). At most [`HISTORY_WEEKS`] windows stay.
pub fn note_week(weeks: &mut Vec<WeekUsage>, window: Window, now: i64) {
    let Some(resets_at) = window.resets_at.filter(|r| *r > now) else {
        return;
    };
    if let Some(week) = weeks
        .iter_mut()
        .find(|w| (w.resets_at - resets_at).abs() < SAME_WINDOW_SECS)
    {
        week.peak = week.peak.max(window.percent);
        week.resets_at = week.resets_at.max(resets_at);
        week.last_seen = Some(week.last_seen.map_or(now, |seen| seen.max(now)));
    } else {
        weeks.push(WeekUsage {
            resets_at,
            peak: window.percent,
            last_seen: Some(now),
        });
        weeks.sort_by_key(|w| w.resets_at);
    }
    let extra = weeks.len().saturating_sub(HISTORY_WEEKS);
    weeks.drain(..extra);
}

/// Values and lock of one login.
#[derive(Debug, Clone, Default)]
pub struct Tracker {
    weeks: Vec<WeekUsage>,
    current: Snapshot,
    updated_at: Option<i64>,
    source: Option<Source>,
    lock: Option<Lock>,
    problem: Option<Problem>,
    /// The values come from the cache file of the previous run, not from a report of this one.
    seeded: bool,
}

/// The last good report of one login, kept on disk so a restart shows it at once (labelled with
/// its age) instead of starting from nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub snapshot: Snapshot,
    /// Unix seconds of the report.
    pub updated_at: i64,
    pub source: Source,
}

/// Read-only view for the control socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageStatus {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    pub models: BTreeMap<String, Window>,
    /// When the values were reported (unix seconds); `None` before the first report.
    pub updated_at: Option<i64>,
    /// Old or never reported: the values may be wrong.
    pub stale: bool,
    pub source: Option<Source>,
    /// Why there is no current value (absent from older dispatchers and while all is well).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    /// The values were kept from the previous run and this run has no own report yet (#988).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seeded: bool,
    /// Weekly windows with their peak, oldest first (#484); absent from older dispatchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weeks: Vec<WeekUsage>,
    /// Daily worker runs recorded for this agent (oldest first, last 9 weeks), so local/unmetered
    /// agents (Pi, OpenCode, Gemini, ACP) appear in "Usage per week".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub daily_runs: Vec<DayRuns>,
}

impl Tracker {
    /// Takes a report. A later report replaces the earlier one completely.
    pub fn record(&mut self, snapshot: Snapshot, source: Source, now: i64) {
        if snapshot.is_empty() {
            return;
        }
        if let Some(week) = snapshot.seven_day {
            note_week(&mut self.weeks, week, now);
        }
        self.current = snapshot;
        self.updated_at = Some(now);
        self.source = Some(source);
        self.problem = None;
        self.seeded = false;
        // A guessed lock ends when a fresh report shows room in every window; so does any lock
        // when the agent's own usage source says so (the limit ended early or was lifted). The
        // lock runs out now rather than vanishing, so the stopped workers get their "continue".
        if let Some(lock) = self.lock.as_mut()
            && (!lock.known || source != Source::StatusLine)
            && lock.until > now
            && self
                .current
                .windows()
                .all(|w| w.effective_percent(now) < 100)
        {
            lock.until = now;
        }
    }

    fn max_percent(&self, now: i64) -> u8 {
        self.current
            .windows()
            .map(|w| w.effective_percent(now))
            .max()
            .unwrap_or(0)
    }

    /// "Limit reached" (`StopFailure`). The lock ends at the reset of the window that is full,
    /// else at the latest known reset, else after [`FALLBACK_LOCK_SECS`].
    pub fn limit_reached(&mut self, now: i64) {
        let full: Vec<i64> = self
            .current
            .windows()
            .filter(|w| w.effective_percent(now) >= 100)
            .filter_map(|w| w.resets_at)
            .collect();
        let latest_future = self
            .current
            .windows()
            .filter_map(|w| w.resets_at)
            .filter(|r| *r > now)
            .max();
        let reset = full
            .into_iter()
            .filter(|r| *r > now)
            .max()
            .or(latest_future.filter(|_| self.max_percent(now) >= 100));
        self.lock = Some(match reset {
            Some(until) => Lock { until, known: true },
            None => Lock {
                until: now + FALLBACK_LOCK_SECS,
                known: false,
            },
        });
        self.updated_at.get_or_insert(now);
        self.source = Some(Source::StopFailure);
    }

    /// The agent said in its own terminal that the login is at its limit
    /// (`agent::limit_notice`): locked until the reset it named, never shorter than a lock
    /// already in force; without a named reset as after [`Self::limit_reached`], unless a lock
    /// holds already. An end beyond [`MAX_SAVED_LOCK_SECS`] is cut back to it.
    pub fn limit_seen(&mut self, until: Option<i64>, now: i64) {
        let Some(until) = until.filter(|u| *u > now) else {
            if !self.locked(now) {
                self.limit_reached(now);
            }
            return;
        };
        let until = until.min(now.saturating_add(MAX_SAVED_LOCK_SECS));
        let until = self
            .lock
            .filter(|l| l.until > now)
            .map_or(until, |l| l.until.max(until));
        self.lock = Some(Lock { until, known: true });
        self.updated_at.get_or_insert(now);
        self.source = Some(Source::StopFailure);
    }

    /// A lock held over a fresh start of the tracker (a new report replaces it): the same
    /// login's limit stays until its end or until a report shows room again.
    pub fn keep_lock(&mut self, lock: Option<Lock>, now: i64) {
        if let Some(lock) = lock.filter(|l| l.until > now) {
            self.lock = Some(lock);
        }
    }

    /// Whether the lock is in force at `now`.
    #[must_use]
    pub fn locked(&self, now: i64) -> bool {
        self.lock.is_some_and(|l| now < l.until)
    }

    /// `true` exactly once after a lock ran out: the caller types "continue" into the sessions.
    pub fn take_unlock(&mut self, now: i64) -> bool {
        match self.lock {
            Some(l) if now >= l.until => {
                self.lock = None;
                true
            }
            _ => false,
        }
    }

    /// Gate for new workers at `threshold` percent.
    #[must_use]
    pub fn gate(&self, now: i64, threshold: u8) -> Gate {
        if let Some(l) = self.lock
            && now < l.until
        {
            return Gate::Locked { until: l.until };
        }
        if self.max_percent(now) >= threshold {
            Gate::Throttled
        } else {
            Gate::Open
        }
    }

    /// Whether the login is at its limit at `now` (locked, or a window full) and when that is
    /// expected to end; sets the pace of the usage queries ([`next_poll_at`]).
    #[must_use]
    pub fn limit_state(&self, now: i64) -> LimitState {
        if let Some(l) = self.lock.filter(|l| now < l.until) {
            return LimitState::AtLimit {
                reset: l.known.then_some(l.until),
            };
        }
        let mut full = self
            .current
            .windows()
            .filter(|w| w.effective_percent(now) >= 100)
            .peekable();
        if full.peek().is_none() {
            return LimitState::Free;
        }
        // The window that frees up last ends the limit; one without a reset time leaves it open.
        let reset = full.try_fold(i64::MIN, |latest, w| w.resets_at.map(|r| latest.max(r)));
        LimitState::AtLimit { reset }
    }

    /// The lock for the cache file, also one that ran out and was not yet taken by
    /// [`Self::take_unlock`]: the next run still owes its stopped workers their "continue".
    #[must_use]
    pub const fn saved_lock(&self) -> Option<Lock> {
        self.lock
    }

    /// Takes over the lock of the previous run unless this run already holds one. An end beyond
    /// [`MAX_SAVED_LOCK_SECS`] is cut back; a guessed lock (no known reset) never lasts longer
    /// than [`FALLBACK_LOCK_SECS`] from now. A lock that ran out while nothing ran stays until
    /// [`Self::take_unlock`] takes it, so the workers it stopped get their "continue" at once.
    pub fn restore_lock(&mut self, lock: Lock, now: i64) {
        if self.lock.is_some() {
            return;
        }
        let longest = if lock.known {
            MAX_SAVED_LOCK_SECS
        } else {
            FALLBACK_LOCK_SECS
        };
        self.lock = Some(Lock {
            until: lock.until.min(now.saturating_add(longest)),
            known: lock.known,
        });
    }

    #[must_use]
    pub fn locked_until(&self, now: i64) -> Option<i64> {
        self.lock.filter(|l| now < l.until).map(|l| l.until)
    }

    /// Age of the last report in seconds, `None` before the first one.
    #[must_use]
    pub fn age(&self, now: i64) -> Option<i64> {
        self.updated_at.map(|t| now - t)
    }

    /// Whether the usage endpoint is worth asking (#2047): the values are missing or older than
    /// [`STALE_AFTER_SECS`], or the login is at its limit (its end shows only there). While
    /// running sessions' status lines keep the values fresh, the endpoint is left alone.
    #[must_use]
    pub fn wants_poll(&self, now: i64) -> bool {
        self.age(now).is_none_or(|a| a > STALE_AFTER_SECS)
            || self.limit_state(now) != LimitState::Free
    }

    /// Notes why the values are not current; `None` clears it. A successful report clears it too.
    pub const fn set_problem(&mut self, problem: Option<Problem>) {
        self.problem = problem;
    }

    #[must_use]
    pub const fn problem(&self) -> Option<Problem> {
        self.problem
    }

    /// The last good report for the cache file; `None` before the first one and while only a
    /// lock signal without values is known.
    #[must_use]
    pub fn saved(&self) -> Option<Saved> {
        let updated_at = self.updated_at?;
        let source = self.source.filter(|s| *s != Source::StopFailure)?;
        (!self.current.is_empty()).then(|| Saved {
            snapshot: self.current.clone(),
            updated_at,
            source,
        })
    }

    /// Takes a saved report (the cache file at start) unless a newer one is held. It is stale by
    /// its age like any other report, so it shows at once labelled with its age; for the start of
    /// new workers it counts for at most [`SAVED_TRUST_SECS`] until this run's first report (#988).
    pub fn seed(&mut self, saved: Saved) {
        if self.updated_at.is_some_and(|t| t >= saved.updated_at) || saved.snapshot.is_empty() {
            return;
        }
        let problem = self.problem;
        self.record(saved.snapshot, saved.source, saved.updated_at);
        self.problem = problem;
        self.seeded = true;
    }

    #[must_use]
    pub fn status(&self, now: i64) -> UsageStatus {
        UsageStatus {
            five_hour: self.current.five_hour,
            seven_day: self.current.seven_day,
            models: self.current.models.clone(),
            updated_at: self.updated_at,
            stale: self.age(now).is_none_or(|a| a > STALE_AFTER_SECS),
            source: self.source,
            problem: self.problem,
            seeded: self.seeded,
            weeks: self.weeks.clone(),
            daily_runs: Vec::new(),
        }
    }

    /// The weekly history for the cache file.
    #[must_use]
    pub fn weeks(&self) -> &[WeekUsage] {
        &self.weeks
    }

    /// Takes over the weekly history of the previous run; windows this run already reported
    /// keep their entry and the higher peak.
    pub fn restore_weeks(&mut self, saved: &[WeekUsage]) {
        let mut weeks = saved.to_vec();
        weeks.sort_by_key(|w| w.resets_at);
        for own in std::mem::take(&mut self.weeks) {
            if let Some(w) = weeks
                .iter_mut()
                .find(|w| (w.resets_at - own.resets_at).abs() < SAME_WINDOW_SECS)
            {
                w.peak = w.peak.max(own.peak);
                w.resets_at = w.resets_at.max(own.resets_at);
                w.last_seen = w.last_seen.max(own.last_seen);
            } else {
                weeks.push(own);
            }
        }
        weeks.sort_by_key(|w| w.resets_at);
        let extra = weeks.len().saturating_sub(HISTORY_WEEKS);
        weeks.drain(..extra);
        self.weeks = weeks;
    }
}

/// What the dispatcher keeps across restarts (`<state dir>/usage-cache.json`): the last good
/// report and the poll schedule per agent, so a restart neither forgets the values nor asks a
/// rate-limited endpoint again at once. Keys are the agent ids (`claude_code`, `codex`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageCache {
    pub agents: BTreeMap<String, Saved>,
    pub polls: BTreeMap<String, PollState>,
    /// The usage-limit locks in force (or run out and not yet taken), so a restart neither
    /// starts workers into a known limit nor forgets to wake the stopped ones at the reset.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub locks: BTreeMap<String, Lock>,
    /// The weekly usage history per agent (#484), oldest window first.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub weeks: BTreeMap<String, Vec<WeekUsage>>,
    /// Daily worker runs per agent (last 9 weeks), for weekly activity of local/unmetered agents.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub daily_runs: BTreeMap<String, Vec<DayRuns>>,
}

/// The persisted part of a [`Poller`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PollState {
    pub next_at: i64,
    pub failures: u32,
    /// Until when the source asked to wait (`Retry-After`); 0 without such a wait. Even a check
    /// the user asks for waits for it.
    #[serde(skip_serializing_if = "is_zero")]
    pub hold_until: i64,
}

const fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// File name of [`UsageCache`] in the state directory.
pub const CACHE_FILE: &str = "usage-cache.json";

impl UsageCache {
    /// Reads the cache; a missing or broken file is an empty cache (it only speeds things up).
    #[must_use]
    pub fn load(dir: &std::path::Path) -> Self {
        std::fs::read_to_string(dir.join(CACHE_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the cache atomically (temporary file, then rename).
    ///
    /// # Errors
    /// The directory is not writable.
    pub fn save(&self, dir: &std::path::Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = dir.join(format!("{CACHE_FILE}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, dir.join(CACHE_FILE))
    }
}

/// Schedule of the OAuth usage poll: a minimum interval, exponential backoff on failures and
/// the server's `Retry-After` when it is longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Poller {
    pub min_interval: i64,
    pub max_backoff: i64,
    /// Wait after a success; at least `min_interval`.
    pub success_interval: i64,
    next_at: i64,
    failures: u32,
    /// The last query, successful or not (0: none yet).
    last_at: i64,
    /// The server's own wait (`Retry-After`) runs until then.
    hold_until: i64,
}

/// Longest server wait honoured; a larger `Retry-After` is cut to it.
pub const MAX_RETRY_AFTER_SECS: i64 = 24 * 3600;

impl Poller {
    #[must_use]
    pub const fn new(min_interval: i64, max_backoff: i64) -> Self {
        Self {
            min_interval,
            max_backoff,
            success_interval: min_interval,
            next_at: 0,
            failures: 0,
            last_at: 0,
            hold_until: 0,
        }
    }

    /// The schedule of the OAuth usage endpoint, the same on the main host and on every worker
    /// machine (#2047): see [`OAUTH_POLL_SUCCESS_SECS`].
    #[must_use]
    pub const fn oauth() -> Self {
        Self::new(OAUTH_POLL_MIN_SECS, OAUTH_POLL_MAX_BACKOFF_SECS)
            .with_success_interval(OAUTH_POLL_SUCCESS_SECS)
    }

    /// The same schedule with a longer wait after a success.
    #[must_use]
    pub const fn with_success_interval(mut self, secs: i64) -> Self {
        self.success_interval = secs;
        self
    }

    /// The schedule as persisted.
    #[must_use]
    pub const fn state(&self) -> PollState {
        PollState {
            next_at: self.next_at,
            failures: self.failures,
            hold_until: self.hold_until,
        }
    }

    /// Continues a persisted schedule. A wait beyond what a single failure could ask for (a clock
    /// jump or a broken file) is cut back.
    pub fn restore(&mut self, state: PollState, now: i64) {
        let longest = self.max_backoff.max(MAX_RETRY_AFTER_SECS);
        self.next_at = state.next_at.min(now.saturating_add(longest));
        self.failures = state.failures.min(20);
        self.hold_until = state
            .hold_until
            .min(now.saturating_add(MAX_RETRY_AFTER_SECS));
        // When the previous run last asked is not kept: count it as just now, so neither the
        // pace at the limit nor a check the user asks for queries again within a minute.
        self.last_at = now;
    }

    /// Continues a persisted schedule at the start of a run (#988): without values that still
    /// count as current (`current` false) the first query goes out at once instead of waiting for
    /// the rest of the previous run's interval. A back-off after failures (a rate limit) stays.
    pub fn restore_at_start(&mut self, state: PollState, now: i64, current: bool) {
        self.restore(state, now);
        if self.failures == 0 && !current {
            self.next_at = self.next_at.min(now);
        }
    }

    #[must_use]
    pub const fn due(&self, now: i64) -> bool {
        now >= self.next_at
    }

    #[must_use]
    pub const fn next_at(&self) -> i64 {
        self.next_at
    }

    #[must_use]
    pub const fn failures(&self) -> u32 {
        self.failures
    }

    /// Shortens the wait while the login is at its limit (`state`, see [`next_poll_at`]); a free
    /// login keeps the normal interval and a back-off after failures is never cut short.
    pub fn pace(&mut self, state: LimitState) {
        if self.failures == 0 && self.last_at > 0 {
            let at_limit = next_poll_at(self.last_at, self.success_interval, state);
            self.next_at = self.next_at.min(at_limit);
        }
    }

    /// A check the user asks for ("Resume now", "Check limits now"): due at once unless the last
    /// query was less than [`MIN_CHECK_SECS`] ago or the source still asks to wait. Returns
    /// whether it is due now.
    pub fn force(&mut self, now: i64) -> bool {
        let rested = self.last_at == 0 || now.saturating_sub(self.last_at) >= MIN_CHECK_SECS;
        if !rested || now < self.hold_until {
            return false;
        }
        self.next_at = self.next_at.min(now);
        true
    }

    pub const fn on_success(&mut self, now: i64) {
        self.last_at = now;
        self.failures = 0;
        let wait = if self.success_interval > self.min_interval {
            self.success_interval
        } else {
            self.min_interval
        };
        self.next_at = now + wait;
    }

    /// A failed poll: wait `min_interval * 2^failures` (at most `max_backoff`), but never less
    /// than `retry_after` seconds when the server named one.
    pub fn on_failure(&mut self, now: i64, retry_after: Option<i64>) {
        let factor = 1_i64 << self.failures.min(20);
        let backoff = self
            .min_interval
            .saturating_mul(factor)
            .min(self.max_backoff);
        let server = retry_after.unwrap_or(0).clamp(0, MAX_RETRY_AFTER_SECS);
        let wait = backoff.max(server).max(self.min_interval);
        self.last_at = now;
        if server > 0 {
            self.hold_until = now + server;
        }
        self.failures = self.failures.saturating_add(1);
        self.next_at = now + wait;
    }

    /// The source refused the query for its rate limit (HTTP 429/503, #2047): as
    /// [`Self::on_failure`], but never sooner than the wait after a success, so a throttled
    /// endpoint is not asked more often than a healthy one.
    pub fn on_rate_limited(&mut self, now: i64, retry_after: Option<i64>) {
        self.on_failure(now, retry_after);
        self.next_at = self.next_at.max(now.saturating_add(self.success_interval));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(percent: u8, resets_at: i64) -> Window {
        Window {
            percent,
            resets_at: Some(resets_at),
        }
    }

    fn snap(five: Option<Window>, seven: Option<Window>) -> Snapshot {
        Snapshot {
            five_hour: five,
            seven_day: seven,
            models: BTreeMap::new(),
        }
    }

    /// #2047: a throttled endpoint is never asked sooner than a healthy one; the server's
    /// longer wait still wins, and even a forced check waits for it.
    /// A report stays current until the next regular query was due and one retry failed:
    /// the poll interval never leaves a ready agent without current figures.
    #[test]
    fn a_report_stays_current_over_the_whole_poll_interval() {
        const { assert!(STALE_AFTER_SECS >= OAUTH_POLL_SUCCESS_SECS + OAUTH_POLL_MIN_SECS) };
    }

    #[test]
    fn a_rate_limit_waits_at_least_the_success_interval() {
        let now = 1_000_000;
        let mut p = Poller::oauth();
        p.on_success(now);
        assert_eq!(p.next_at(), now + OAUTH_POLL_SUCCESS_SECS);
        let at = p.next_at();
        p.on_rate_limited(at, None);
        assert_eq!(p.next_at(), at + OAUTH_POLL_SUCCESS_SECS);
        let at = p.next_at();
        p.on_rate_limited(at, Some(7200));
        assert_eq!(p.next_at(), at + 7200);
        assert!(
            !p.force(at + 600),
            "a check the user asks for waits for the server"
        );
        // A plain failure (no answer) keeps its shorter first retry.
        let mut q = Poller::oauth();
        q.on_failure(now, None);
        assert_eq!(q.next_at(), now + OAUTH_POLL_MIN_SECS);
    }

    /// #2047: while status lines keep the values fresh, the endpoint is not asked; stale values
    /// or a login at its limit ask it.
    #[test]
    fn fresh_values_need_no_poll() {
        let now = 1_000_000;
        let mut t = Tracker::default();
        assert!(t.wants_poll(now), "no values yet");
        t.record(snap(Some(w(30, now + 3600)), None), Source::StatusLine, now);
        assert!(!t.wants_poll(now + 60));
        assert!(t.wants_poll(now + STALE_AFTER_SECS + 1));
        t.record(
            snap(Some(w(100, now + 3600)), None),
            Source::StatusLine,
            now + 120,
        );
        assert!(t.wants_poll(now + 180), "at the limit its end is asked for");
    }

    #[test]
    fn weekly_history_keeps_the_peak_per_window() {
        let mut t = Tracker::default();
        let reset = 10 * WEEK_SECS;
        t.record(
            snap(None, Some(w(10, reset))),
            Source::StatusLine,
            reset - 5 * 86_400,
        );
        t.record(
            snap(None, Some(w(35, reset))),
            Source::StatusLine,
            reset - 3 * 86_400,
        );
        // Another source rounds the same reset differently: still the same window.
        t.record(
            snap(None, Some(w(30, reset + 60))),
            Source::Oauth,
            reset - 2 * 86_400,
        );
        assert_eq!(
            t.weeks(),
            &[WeekUsage {
                resets_at: reset + 60,
                peak: 35,
                last_seen: Some(reset - 2 * 86_400),
            }]
        );
        // The next window opens its own entry, starting low again.
        t.record(
            snap(None, Some(w(4, reset + WEEK_SECS))),
            Source::StatusLine,
            reset + 3600,
        );
        assert_eq!(t.weeks().len(), 2);
        assert_eq!(t.weeks()[1].peak, 4);
        assert_eq!(t.status(reset + 3600).weeks, t.weeks());
    }

    #[test]
    fn weekly_history_skips_passed_resets_and_missing_windows() {
        let mut t = Tracker::default();
        // A weekly window without a reset, or one whose reset passed, says nothing of a week.
        t.record(
            snap(
                None,
                Some(Window {
                    percent: 50,
                    resets_at: None,
                }),
            ),
            Source::StatusLine,
            100,
        );
        t.record(snap(None, Some(w(80, 50))), Source::StatusLine, 100);
        t.record(snap(Some(w(20, 9_000)), None), Source::StatusLine, 100);
        assert!(t.weeks().is_empty());
        assert!(t.status(100).weeks.is_empty());
    }

    #[test]
    fn weekly_history_is_bounded_and_survives_a_restart() {
        let mut weeks = Vec::new();
        for i in 1..=(HISTORY_WEEKS as i64 + 3) {
            note_week(&mut weeks, w(1, i * WEEK_SECS), i * WEEK_SECS - 10);
        }
        assert_eq!(weeks.len(), HISTORY_WEEKS);
        assert_eq!(weeks[0].resets_at, 4 * WEEK_SECS);

        let mut before = Tracker::default();
        before.record(
            snap(None, Some(w(40, 3 * WEEK_SECS))),
            Source::Oauth,
            WEEK_SECS,
        );
        before.record(
            snap(None, Some(w(60, 4 * WEEK_SECS))),
            Source::Oauth,
            3 * WEEK_SECS + 1,
        );
        let mut cache = UsageCache::default();
        cache
            .weeks
            .insert("claude_code".into(), before.weeks().to_vec());
        let dir = tempfile::tempdir().unwrap();
        cache.save(dir.path()).unwrap();
        let loaded = UsageCache::load(dir.path());

        // The new run already saw the running window higher than the file says.
        let mut after = Tracker::default();
        after.record(
            snap(None, Some(w(70, 4 * WEEK_SECS))),
            Source::Oauth,
            3 * WEEK_SECS + 9,
        );
        after.restore_weeks(&loaded.weeks["claude_code"]);
        assert_eq!(
            after.weeks(),
            &[
                WeekUsage {
                    resets_at: 3 * WEEK_SECS,
                    peak: 40,
                    last_seen: Some(WEEK_SECS),
                },
                WeekUsage {
                    resets_at: 4 * WEEK_SECS,
                    peak: 70,
                    last_seen: Some(3 * WEEK_SECS + 9),
                },
            ]
        );
    }

    #[test]
    fn weekly_history_keeps_the_last_report_and_reads_older_files() {
        // A cache file from before #1846 has no `last_seen`: the coverage stays unknown, and
        // nothing writes one it never had.
        let old = r#"{"weeks":{"claude_code":[{"resets_at":1795338000,"peak":30},
            {"resets_at":1795942800,"peak":36}]}}"#;
        let cache: UsageCache = serde_json::from_str(old).unwrap();
        let saved = &cache.weeks["claude_code"];
        assert!(saved.iter().all(|w| w.last_seen.is_none()));
        let text = serde_json::to_string(&cache).unwrap();
        assert!(!text.contains("last_seen"));

        // The running window is reported again after the restart: from then on its last report
        // is known and moves with every report; the finished one keeps its unknown coverage.
        let mut t = Tracker::default();
        t.restore_weeks(saved);
        t.record(
            snap(None, Some(w(37, 1_795_942_800))),
            Source::Oauth,
            1_795_433_000,
        );
        t.record(
            snap(None, Some(w(37, 1_795_942_800))),
            Source::Oauth,
            1_795_440_000,
        );
        assert_eq!(t.weeks()[0].last_seen, None);
        assert_eq!(t.weeks()[1].last_seen, Some(1_795_440_000));
        assert_eq!(t.weeks()[1].peak, 37);

        // An older report taken over from the file never moves the last report back.
        let mut back = t.weeks().to_vec();
        back[1].last_seen = Some(1_795_400_000);
        t.restore_weeks(&back);
        assert_eq!(t.weeks()[1].last_seen, Some(1_795_440_000));
        let json = serde_json::to_value(t.weeks()[1]).unwrap();
        assert_eq!(json["last_seen"], 1_795_440_000);
    }

    #[test]
    fn status_line_parsing_table() {
        type Expected = Option<(Option<u8>, Option<u8>)>;
        let cases: &[(&str, Expected)] = &[
            (
                r#"{"rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1738425600},"seven_day":{"used_percentage":41.2,"resets_at":1738857600}}}"#,
                Some((Some(24), Some(41))),
            ),
            (
                r#"{"rate_limits":{"five_hour":{"used_percentage":90}}}"#,
                Some((Some(90), None)),
            ),
            (
                r#"{"rate_limits":{"seven_day":{"used_percentage":120.0}}}"#,
                Some((None, Some(100))),
            ),
            // Window without a percentage, empty limits, no limits, broken JSON.
            (r#"{"rate_limits":{"five_hour":{"resets_at":1}}}"#, None),
            (r#"{"rate_limits":{}}"#, None),
            (r#"{"model":"x"}"#, None),
            ("not json", None),
            ("", None),
        ];
        for (json, expected) in cases {
            let got = parse_status_line(json).map(|s| {
                (
                    s.five_hour.map(|w| w.percent),
                    s.seven_day.map(|w| w.percent),
                )
            });
            assert_eq!(&got, expected, "{json}");
        }
    }

    #[test]
    fn status_line_keeps_reset_time_and_missing_reset() {
        let s = parse_status_line(
            r#"{"rate_limits":{"five_hour":{"used_percentage":10,"resets_at":1738425600},"seven_day":{"used_percentage":5}}}"#,
        )
        .unwrap();
        assert_eq!(s.five_hour, Some(w(10, 1_738_425_600)));
        assert_eq!(
            s.seven_day,
            Some(Window {
                percent: 5,
                resets_at: None
            })
        );
    }

    #[test]
    fn oauth_parsing_reads_models_and_ignores_the_rest() {
        let json = r#"{"five_hour":{"utilization":6.0,"resets_at":"2025-11-04T04:59:59.943648+00:00"},
            "seven_day":{"utilization":35.0,"resets_at":"2025-11-06T03:59:59+00:00"},
            "seven_day_oauth_apps":null,"seven_day_opus":{"utilization":2.0,"resets_at":null},
            "seven_day_sonnet":{"utilization":12.4,"resets_at":"2025-11-06T03:59:59+00:00"},
            "extra_usage":{"is_enabled":false},"iguana_necktie":null}"#;
        let s = parse_oauth_usage(json).unwrap();
        assert_eq!(s.five_hour.unwrap().percent, 6);
        assert_eq!(s.five_hour.unwrap().resets_at, Some(1_762_232_399));
        assert_eq!(s.seven_day.unwrap().percent, 35);
        assert_eq!(
            s.models.keys().map(String::as_str).collect::<Vec<_>>(),
            ["opus", "sonnet"]
        );
        assert_eq!(s.models["opus"].resets_at, None);
        assert_eq!(s.models["sonnet"].percent, 12);
        assert!(parse_oauth_usage("{}").is_none());
        assert!(parse_oauth_usage("[]").is_none());
    }

    #[test]
    fn gate_table() {
        // (five, seven, threshold, now, expected)
        let cases = [
            (Some(w(50, 1000)), Some(w(50, 1000)), 90, 100, Gate::Open),
            (
                Some(w(90, 1000)),
                Some(w(10, 1000)),
                90,
                100,
                Gate::Throttled,
            ),
            (
                Some(w(10, 1000)),
                Some(w(95, 1000)),
                90,
                100,
                Gate::Throttled,
            ),
            (Some(w(89, 1000)), None, 90, 100, Gate::Open),
            (Some(w(89, 1000)), None, 80, 100, Gate::Throttled),
            // The window already reset: it counts as empty.
            (Some(w(99, 50)), Some(w(10, 1000)), 90, 100, Gate::Open),
        ];
        for (five, seven, threshold, now, expected) in cases {
            let mut t = Tracker::default();
            t.record(snap(five, seven), Source::StatusLine, now);
            assert_eq!(t.gate(now, threshold), expected, "{five:?} {seven:?}");
        }
        assert_eq!(Tracker::default().gate(0, 90), Gate::Open, "nothing known");
    }

    #[test]
    fn model_window_gates_too() {
        let mut s = snap(Some(w(1, 1000)), Some(w(1, 1000)));
        s.models.insert("opus".into(), w(97, 1000));
        let mut t = Tracker::default();
        t.record(s, Source::Oauth, 0);
        assert_eq!(t.gate(1, 90), Gate::Throttled);
    }

    #[test]
    fn lock_runs_until_the_reset_and_unlocks_once() {
        let mut t = Tracker::default();
        t.record(
            snap(Some(w(100, 500)), Some(w(40, 9000))),
            Source::StatusLine,
            100,
        );
        t.limit_reached(110);
        assert_eq!(t.gate(110, 90), Gate::Locked { until: 500 });
        assert!(t.locked(499));
        assert!(!t.take_unlock(499));
        assert!(!t.locked(500));
        assert!(t.take_unlock(500));
        assert!(!t.take_unlock(501), "only once");
        assert_eq!(t.gate(501, 90), Gate::Open, "the full window reset");
    }

    /// The weekly window full, the five-hour one not: the lock and the tile's "Paused until" run
    /// to the weekly reset (the report: Claude's "resets Nov 22, 7am" matched "Sun 07:00"), not
    /// to the earlier five-hour reset.
    #[test]
    fn a_full_weekly_window_locks_until_its_reset() {
        let mut t = Tracker::default();
        t.record(
            snap(Some(w(30, 2_000)), Some(w(100, 90_000))),
            Source::StatusLine,
            100,
        );
        t.limit_reached(110);
        assert_eq!(t.gate(110, 90), Gate::Locked { until: 90_000 });
        assert!(t.locked(2_001), "the five-hour reset does not lift it");
        assert!(!t.locked(90_000));
    }

    /// The agent's own notice (`agent::limit_notice`) locks until the reset it named, keeps a
    /// later lock already in force, and without a reset guesses like a limit stop.
    #[test]
    fn a_notice_in_the_terminal_locks_until_its_reset() {
        let mut t = Tracker::default();
        t.limit_seen(Some(400_000), 1000);
        assert_eq!(t.gate(1001, 90), Gate::Locked { until: 400_000 });
        assert_eq!(
            t.limit_state(1001),
            LimitState::AtLimit {
                reset: Some(400_000)
            }
        );
        t.limit_seen(Some(5000), 1100);
        assert_eq!(
            t.locked_until(1101),
            Some(400_000),
            "a shorter notice keeps the lock"
        );
        let mut t = Tracker::default();
        t.limit_seen(None, 1000);
        assert_eq!(t.locked_until(1001), Some(1000 + FALLBACK_LOCK_SECS));
        let mut t = Tracker::default();
        t.limit_seen(Some(i64::MAX), 1000);
        assert_eq!(t.locked_until(1001), Some(1000 + MAX_SAVED_LOCK_SECS));
        // Carried over a fresh tracker; one that ran out is not.
        let mut fresh = Tracker::default();
        fresh.keep_lock(t.saved_lock(), 2000);
        assert!(fresh.locked(2001));
        let mut fresh = Tracker::default();
        fresh.keep_lock(
            Some(Lock {
                until: 10,
                known: true,
            }),
            2000,
        );
        assert!(!fresh.locked(2001));
    }

    #[test]
    fn lock_without_known_reset_is_a_guess_and_a_low_report_lifts_it() {
        let mut t = Tracker::default();
        t.limit_reached(1000);
        assert_eq!(
            t.gate(1001, 90),
            Gate::Locked {
                until: 1000 + FALLBACK_LOCK_SECS
            }
        );
        t.record(snap(Some(w(20, 5000)), None), Source::Oauth, 1100);
        assert!(!t.locked(1101));
        // A known reset is not lifted by a report.
        let mut t = Tracker::default();
        t.record(snap(Some(w(100, 4000)), None), Source::StatusLine, 1000);
        t.limit_reached(1001);
        t.record(snap(Some(w(30, 9000)), None), Source::StatusLine, 1002);
        assert!(t.locked(1003));
    }

    #[test]
    fn stale_marking() {
        let mut t = Tracker::default();
        assert!(t.status(0).stale, "never reported");
        t.record(snap(Some(w(10, 99_999)), None), Source::Oauth, 1000);
        assert!(!t.status(1000 + STALE_AFTER_SECS).stale);
        assert!(t.status(1001 + STALE_AFTER_SECS).stale);
        assert_eq!(t.status(1000).source, Some(Source::Oauth));
        // An empty report changes nothing.
        t.record(Snapshot::default(), Source::StatusLine, 2000);
        assert_eq!(t.status(2000).updated_at, Some(1000));
    }

    #[test]
    fn poller_backoff_and_retry_after() {
        let mut p = Poller::new(300, 3600);
        assert!(p.due(0));
        p.on_success(1000);
        assert!(!p.due(1299));
        assert!(p.due(1300));
        let waits: Vec<i64> = (0..6)
            .map(|_| {
                p.on_failure(0, None);
                p.next_at()
            })
            .collect();
        assert_eq!(waits, [300, 600, 1200, 2400, 3600, 3600]);
        // Retry-After longer than the backoff wins, a shorter one does not shorten it.
        let mut p = Poller::new(300, 3600);
        p.on_failure(0, Some(1800));
        assert_eq!(p.next_at(), 1800);
        p.on_failure(0, Some(10));
        assert_eq!(p.next_at(), 600);
        p.on_success(0);
        assert_eq!(p.failures(), 0);
        assert_eq!(p.next_at(), 300);
    }

    #[test]
    fn last_good_value_survives_a_restart_with_its_age() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Tracker::default();
        assert!(t.saved().is_none(), "nothing reported yet");
        t.record(
            snap(Some(w(34, 9000)), Some(w(21, 99_000))),
            Source::Oauth,
            1000,
        );
        let mut cache = UsageCache::default();
        cache
            .agents
            .insert("claude_code".into(), t.saved().unwrap());
        cache.polls.insert(
            "claude_code".into(),
            PollState {
                next_at: 1300,
                failures: 2,
                ..Default::default()
            },
        );
        cache.save(dir.path()).unwrap();

        // A new process: the value is there at once, labelled stale by its age.
        let loaded = UsageCache::load(dir.path());
        assert_eq!(loaded, cache);
        let mut fresh = Tracker::default();
        fresh.seed(loaded.agents["claude_code"].clone());
        let status = fresh.status(1000 + STALE_AFTER_SECS + 1);
        assert_eq!(status.five_hour.map(|w| w.percent), Some(34));
        assert_eq!(status.updated_at, Some(1000));
        assert!(status.stale);
        assert_eq!(status.source, Some(Source::Oauth));

        // A newer live value is not overwritten by an older saved one.
        let mut live = Tracker::default();
        live.record(snap(Some(w(50, 9000)), None), Source::StatusLine, 2000);
        live.seed(loaded.agents["claude_code"].clone());
        assert_eq!(live.status(2000).five_hour.map(|w| w.percent), Some(50));

        // A broken or missing file is just an empty cache.
        std::fs::write(dir.path().join(CACHE_FILE), "{broken").unwrap();
        assert_eq!(UsageCache::load(dir.path()), UsageCache::default());
        assert_eq!(
            UsageCache::load(&dir.path().join("none")),
            UsageCache::default()
        );
    }

    #[test]
    fn a_lock_signal_alone_is_not_saved() {
        let mut t = Tracker::default();
        t.limit_reached(100);
        assert!(t.saved().is_none());
    }

    #[test]
    fn a_rate_limit_keeps_the_values_and_names_the_reason() {
        let mut t = Tracker::default();
        t.record(snap(Some(w(34, 9000)), None), Source::Oauth, 1000);
        t.set_problem(Some(Problem::RateLimited { until: 4000 }));
        let status = t.status(1100);
        assert_eq!(
            status.five_hour.map(|w| w.percent),
            Some(34),
            "one 429 never blanks"
        );
        assert_eq!(status.problem, Some(Problem::RateLimited { until: 4000 }));
        // Seeding keeps the reason; a real report clears it.
        t.seed(Saved {
            snapshot: snap(Some(w(1, 9000)), None),
            updated_at: 1050,
            source: Source::Oauth,
        });
        assert_eq!(t.problem(), Some(Problem::RateLimited { until: 4000 }));
        t.record(snap(Some(w(40, 9000)), None), Source::StatusLine, 1200);
        assert_eq!(t.status(1200).problem, None);
        // The reason travels in the status JSON and older replies without it still parse.
        let json = serde_json::to_string(&t.status(1200)).unwrap();
        assert!(!json.contains("problem"));
        t.set_problem(Some(Problem::NotSignedIn));
        let json = serde_json::to_string(&t.status(1200)).unwrap();
        assert!(
            json.contains(r#""problem":{"kind":"not_signed_in"}"#),
            "{json}"
        );
    }

    #[test]
    fn poller_persists_its_schedule_and_caps_the_server_wait() {
        let mut p = Poller::new(300, 3600).with_success_interval(900);
        p.on_success(0);
        assert_eq!(p.next_at(), 900, "a success waits the longer interval");
        p.on_failure(1000, Some(600));
        let state = p.state();
        assert_eq!(
            state,
            PollState {
                next_at: 1600,
                failures: 1,
                hold_until: 1600
            }
        );

        // A restart continues the wait instead of asking at once.
        let mut q = Poller::new(300, 3600);
        q.restore(state, 1100);
        assert!(!q.due(1100));
        assert!(q.due(1600));
        assert_eq!(q.failures(), 1);

        // A day-long Retry-After is honoured, a longer one is cut to a day.
        let mut r = Poller::new(300, 3600);
        r.on_failure(0, Some(10 * 24 * 3600));
        assert_eq!(r.next_at(), MAX_RETRY_AFTER_SECS);
        // A broken file far in the future is cut back too.
        let mut b = Poller::new(300, 3600);
        b.restore(
            PollState {
                next_at: i64::MAX,
                failures: 99,
                hold_until: i64::MAX,
            },
            0,
        );
        assert_eq!(b.next_at(), MAX_RETRY_AFTER_SECS);
        assert_eq!(b.failures(), 20);
    }
    #[test]
    fn a_restart_asks_at_once_unless_current_or_backing_off() {
        // The previous run succeeded at 0 and would ask again at 900.
        let mut p = Poller::new(300, 3600).with_success_interval(900);
        p.on_success(0);
        let after_success = p.state();
        // Restart at 100 without current values: ask at once (#988).
        let mut q = Poller::new(300, 3600).with_success_interval(900);
        q.restore_at_start(after_success, 100, false);
        assert!(q.due(100));
        // With values that still count, the interval continues.
        let mut c = Poller::new(300, 3600).with_success_interval(900);
        c.restore_at_start(after_success, 100, true);
        assert!(!c.due(100));
        // A back-off after a failure (rate limit) is never cut short.
        p.on_failure(1000, Some(600));
        let mut f = Poller::new(300, 3600);
        f.restore_at_start(p.state(), 1100, false);
        assert!(!f.due(1100));
        assert!(f.due(1600));
    }

    #[test]
    fn a_seeded_report_is_marked_until_the_first_own_report() {
        let mut t = Tracker::default();
        t.seed(Saved {
            snapshot: snap(Some(w(20, 90_000)), None),
            updated_at: 1000,
            source: Source::CodexAppServer,
        });
        let status = t.status(1000 + STALE_AFTER_SECS + 1);
        assert!(status.seeded);
        assert!(status.stale, "still labelled with its age");
        assert!(
            serde_json::to_string(&status)
                .unwrap()
                .contains(r#""seeded":true"#)
        );
        t.record(
            snap(Some(w(30, 90_000)), None),
            Source::CodexAppServer,
            2100,
        );
        let status = t.status(2100);
        assert!(!status.seeded);
        assert!(!serde_json::to_string(&status).unwrap().contains("seeded"));
    }

    #[test]
    fn the_poll_interval_shortens_only_at_the_limit() {
        let at = |reset| LimitState::AtLimit { reset };
        // (last query, limit state, next query); the normal interval is 900 s.
        let cases = [
            // Free: the normal interval.
            (1000, LimitState::Free, 1900),
            // At the limit, reset unknown: every 5 minutes.
            (1000, at(None), 1000 + LOCKED_POLL_SECS),
            // Reset far ahead: still every 5 minutes.
            (1000, at(Some(9000)), 1000 + LOCKED_POLL_SECS),
            // Reset sooner than 5 minutes: just after it.
            (1000, at(Some(1200)), 1200 + RESET_GRACE_SECS),
            // Reset right ahead or already passed: never sooner than a minute.
            (1000, at(Some(1010)), 1000 + MIN_POLL_SECS),
            (1000, at(Some(500)), 1000 + MIN_POLL_SECS),
        ];
        for (last, state, expected) in cases {
            assert_eq!(next_poll_at(last, 900, state), expected, "{state:?}");
        }
        // A normal interval below 5 minutes is not lengthened.
        assert_eq!(next_poll_at(0, 120, at(None)), 120);
    }

    #[test]
    fn the_limit_state_names_the_end_when_known() {
        let mut t = Tracker::default();
        assert_eq!(t.limit_state(0), LimitState::Free);
        t.record(
            snap(Some(w(100, 4000)), Some(w(50, 9000))),
            Source::Oauth,
            1000,
        );
        assert_eq!(
            t.limit_state(1000),
            LimitState::AtLimit { reset: Some(4000) }
        );
        assert_eq!(t.limit_state(4000), LimitState::Free, "the window reset");
        // A full window without a reset time leaves the end open.
        t.record(
            snap(
                Some(Window {
                    percent: 100,
                    resets_at: None,
                }),
                None,
            ),
            Source::Oauth,
            1000,
        );
        assert_eq!(t.limit_state(1000), LimitState::AtLimit { reset: None });
        // A guessed lock: at the limit, end unknown.
        let mut g = Tracker::default();
        g.limit_reached(1000);
        assert_eq!(g.limit_state(1001), LimitState::AtLimit { reset: None });
    }

    #[test]
    fn the_poller_follows_the_limit_and_falls_back_to_the_normal_pace() {
        let mut p = Poller::new(300, 3600).with_success_interval(900);
        p.on_success(1000);
        p.pace(LimitState::Free);
        assert_eq!(p.next_at(), 1900, "free: the normal interval");
        p.pace(LimitState::AtLimit { reset: None });
        assert_eq!(p.next_at(), 1300, "at the limit: every 5 minutes");
        p.pace(LimitState::AtLimit { reset: Some(1100) });
        assert_eq!(p.next_at(), 1115, "just after a sooner reset");
        p.on_success(1115);
        p.pace(LimitState::Free);
        assert_eq!(p.next_at(), 2015, "free again: the normal interval");
        // A back-off after a failure is never cut short.
        p.on_failure(3000, None);
        p.pace(LimitState::AtLimit { reset: Some(3010) });
        assert_eq!(p.next_at(), 3300);
    }

    #[test]
    fn a_check_on_request_waits_half_a_minute_and_for_the_server() {
        let mut p = Poller::new(300, 3600).with_success_interval(900);
        assert!(p.force(0), "nothing asked yet");
        p.on_success(1000);
        assert!(!p.force(1029), "less than 30 seconds after the last query");
        assert!(!p.due(1029));
        assert!(p.force(1030));
        assert!(p.due(1030));
        // The server asked to wait: even a check on request waits for it.
        p.on_failure(2000, Some(1800));
        assert!(!p.force(2100));
        assert!(!p.force(3799));
        assert!(p.force(3800));
        // The server's wait survives a restart; the minute counts from the restart.
        p.on_failure(5000, Some(1800));
        let mut q = Poller::new(300, 3600);
        q.restore(p.state(), 5100);
        assert!(!q.force(6000));
        assert!(q.force(6800));
        let mut r = Poller::new(300, 3600);
        r.restore(PollState::default(), 100);
        assert!(!r.force(129));
        assert!(r.force(130));
    }

    #[test]
    fn a_lock_survives_a_restart_and_wakes_at_its_reset() {
        // Limit reached with a known reset: the lock goes into the cache file.
        let mut t = Tracker::default();
        t.record(snap(Some(w(100, 5000)), None), Source::StatusLine, 1000);
        t.limit_reached(1000);
        let mut cache = UsageCache::default();
        cache
            .locks
            .insert("claude_code".into(), t.saved_lock().unwrap());
        let dir = tempfile::tempdir().unwrap();
        cache.save(dir.path()).unwrap();
        // The restart re-arms the same reset: locked until then, the next query just after it.
        let loaded = UsageCache::load(dir.path());
        let mut after = Tracker::default();
        after.restore_lock(loaded.locks["claude_code"], 2000);
        assert!(after.locked(4999));
        assert_eq!(
            after.limit_state(2000),
            LimitState::AtLimit { reset: Some(5000) }
        );
        let mut p = Poller::new(300, 3600).with_success_interval(900);
        p.restore(PollState::default(), 2000);
        p.on_success(4900);
        p.pace(after.limit_state(4900));
        assert!(!p.due(4999));
        assert!(p.due(5000 + RESET_GRACE_SECS), "asks just after the reset");
        // At the reset the lock runs out once, so the stopped workers get their "continue".
        assert!(!after.take_unlock(4999));
        assert!(after.take_unlock(5000));
        assert!(!after.take_unlock(5001));
    }

    #[test]
    fn a_restored_lock_is_bounded() {
        let mut far = Tracker::default();
        far.restore_lock(
            Lock {
                until: i64::MAX,
                known: true,
            },
            1000,
        );
        assert_eq!(far.locked_until(1000), Some(1000 + MAX_SAVED_LOCK_SECS));
        // A guess (no known reset) lasts at most the fallback from now.
        let mut guess = Tracker::default();
        guess.restore_lock(
            Lock {
                until: 99_999,
                known: false,
            },
            1000,
        );
        assert_eq!(guess.locked_until(1000), Some(1000 + FALLBACK_LOCK_SECS));
        // A lock of this run is never replaced by the file's.
        let mut own = Tracker::default();
        own.restore_lock(
            Lock {
                until: 3000,
                known: true,
            },
            1000,
        );
        own.restore_lock(
            Lock {
                until: 9000,
                known: true,
            },
            1000,
        );
        assert_eq!(own.locked_until(1000), Some(3000));
        // A file of an older dispatcher has no locks.
        let old: UsageCache = serde_json::from_str(r#"{"agents":{},"polls":{}}"#).unwrap();
        assert!(old.locks.is_empty());
    }

    #[test]
    fn without_a_known_reset_the_check_falls_back_and_finds_an_early_end() {
        // Limit reached, no reset time known: a guessed lock, asked again after LOCKED_POLL_SECS.
        let mut t = Tracker::default();
        t.limit_reached(1000);
        assert_eq!(t.limit_state(1000), LimitState::AtLimit { reset: None });
        let mut p = Poller::new(300, 3600).with_success_interval(900);
        p.on_success(1000);
        p.pace(t.limit_state(1000));
        assert_eq!(p.next_at(), 1000 + LOCKED_POLL_SECS);
        // The fallback query finds room: the lock ends then.
        t.record(snap(Some(w(10, 20_000)), None), Source::Oauth, 1300);
        assert!(!t.locked(1300));
        assert!(t.take_unlock(1300));
        assert_eq!(t.limit_state(1300), LimitState::Free);
    }

    #[test]
    fn a_check_on_request_lifts_a_known_lock_or_keeps_it() {
        // A changed subscription: the reset is hours away, the source says free now.
        let mut t = Tracker::default();
        t.record(snap(Some(w(100, 50_000)), None), Source::StatusLine, 1000);
        t.limit_reached(1000);
        let mut still = t.clone();
        t.record(snap(Some(w(3, 50_000)), None), Source::Oauth, 1200);
        assert!(!t.locked(1200), "free again: the lock ends at once");
        assert!(t.take_unlock(1200));
        // Still at the limit: the lock and its reset stay, with the fresh numbers.
        still.record(snap(Some(w(100, 50_000)), None), Source::Oauth, 1200);
        assert_eq!(still.locked_until(1200), Some(50_000));
        assert_eq!(still.status(1200).updated_at, Some(1200));
    }

    #[test]
    fn the_usage_source_lifts_a_lock_that_ended_early() {
        let mut t = Tracker::default();
        t.record(snap(Some(w(100, 9000)), None), Source::StatusLine, 1000);
        t.limit_reached(1000);
        assert!(t.locked(1100));
        // The usage source still says full: the lock stays.
        t.record(snap(Some(w(100, 9000)), None), Source::Oauth, 1100);
        assert!(t.locked(1101));
        assert!(!t.take_unlock(1101));
        // It says there is room again: the lock runs out now, the workers get "continue" once.
        t.record(snap(Some(w(40, 9000)), None), Source::Oauth, 1400);
        assert!(!t.locked(1400));
        assert_eq!(t.limit_state(1400), LimitState::Free);
        assert!(t.take_unlock(1400));
        assert!(!t.take_unlock(1401));
    }

    #[test]
    fn note_day_run_counts_same_day_sorts_and_caps_at_nine_weeks() {
        let mut days = Vec::new();
        // Same UTC day increments runs (day is stored as UTC midnight unix seconds).
        note_day_run(&mut days, 10 * 86_400 + 100);
        note_day_run(&mut days, 10 * 86_400 + 500);
        assert_eq!(
            days,
            vec![DayRuns {
                day: 10 * 86_400,
                runs: 2
            }]
        );
        // Earlier day stays sorted oldest-first.
        note_day_run(&mut days, 8 * 86_400);
        assert_eq!(
            days,
            vec![
                DayRuns {
                    day: 8 * 86_400,
                    runs: 1
                },
                DayRuns {
                    day: 10 * 86_400,
                    runs: 2
                }
            ]
        );
        // Never keeps more than MAX_RUN_DAYS (63 days = 9 weeks).
        for d in 20..100 {
            note_day_run(&mut days, d * 86_400);
        }
        assert_eq!(days.len(), MAX_RUN_DAYS);
        assert_eq!(
            days.first().unwrap().day,
            (100 - MAX_RUN_DAYS as i64) * 86_400
        );
        assert_eq!(days.last().unwrap().day, 99 * 86_400);
    }
}
