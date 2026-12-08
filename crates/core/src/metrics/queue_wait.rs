//! Queue waiting time (#483): how long ready issues waited in the dispatcher's queue before a
//! worker picked them up, per week. The dispatcher keeps the waits it measured (from the
//! classifier's ready decision to the pickup, the `queue.wait` step of #749) and the spans of
//! time it ran in `queue-waits.json` of its state folder, because its log rotates after a few
//! days. The app asks the running dispatcher for that history and buckets it into the caller's
//! local weeks here. A week the dispatcher did not run in at all has no data, never a zero.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// File in the dispatcher's state folder.
pub const FILE_NAME: &str = "queue-waits.json";
/// How long waits and run spans are kept: thirteen weeks plus a day.
pub const KEEP_MS: i64 = (13 * 7 + 1) * 86_400_000;
/// Most waits kept, the newest first; older ones are dropped beyond it.
pub const MAX_WAITS: usize = 5_000;
/// Most run spans kept.
pub const MAX_SPANS: usize = 2_000;
/// A sign of life within this gap of the last span's end extends it (a restart, a slow round);
/// a longer silence starts a new span.
pub const GAP_MS: i64 = 30 * 60_000;

/// One pickup: when the worker was started (unix milliseconds) and how long the issue had waited
/// in the queue before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    pub at: i64,
    pub ms: u64,
}

/// A stretch of time the dispatcher ran (unix milliseconds, `from` to `to`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

/// What the dispatcher keeps: its measured waits and when it ran, both oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub waits: Vec<Wait>,
    #[serde(default)]
    pub up: Vec<Span>,
}

impl History {
    /// The dispatcher runs at `now`: extends the last span or starts a new one.
    pub fn alive(&mut self, now: i64) {
        match self.up.last_mut() {
            Some(last) if now >= last.from && now - last.to <= GAP_MS => {
                last.to = last.to.max(now);
            }
            _ => self.up.push(Span { from: now, to: now }),
        }
    }

    /// A worker was started at `at` after the issue waited `ms` in the queue.
    pub fn record(&mut self, at: i64, ms: u64) {
        self.alive(at);
        self.waits.push(Wait { at, ms });
    }

    /// Drops what is older than [`KEEP_MS`] before `now` and caps both lists, the newest kept.
    pub fn prune(&mut self, now: i64) {
        let cutoff = now - KEEP_MS;
        self.waits.retain(|w| w.at >= cutoff);
        self.up.retain(|s| s.to >= cutoff);
        let extra = self.waits.len().saturating_sub(MAX_WAITS);
        self.waits.drain(..extra);
        let extra = self.up.len().saturating_sub(MAX_SPANS);
        self.up.drain(..extra);
    }
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Reads the file; a missing or broken one knows nothing yet.
#[must_use]
pub fn load(state_dir: &Path) -> History {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Writes the file through a temporary sibling. Only the dispatcher writes it.
///
/// # Errors
/// The folder or file cannot be written.
pub fn save(state_dir: &Path, history: &History) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec(history).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// One week of the overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueWeek {
    /// Start of the week as an RFC 3339 instant, echoed from the caller.
    #[serde(with = "time::serde::rfc3339")]
    pub start: OffsetDateTime,
    /// The dispatcher ran at some time in this week; without that the week has no data.
    pub covered: bool,
    /// Workers started in this week after a measured queue wait.
    pub runs: u32,
    /// Median wait of those starts in seconds, `None` without any.
    pub median_secs: Option<u64>,
    /// Longest of those waits in seconds, `None` without any.
    pub longest_secs: Option<u64>,
}

/// The weeks asked for, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueWaits {
    pub weeks: Vec<QueueWeek>,
}

fn ms_of(at: OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

fn median(values: &mut [u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        values[mid - 1] + (values[mid] - values[mid - 1]) / 2
    } else {
        values[mid]
    })
}

/// Buckets `history` into weeks. Week `i` spans `[week_starts[i], week_starts[i + 1])`, the last
/// one `[last start, end)`; a start counts in the week it happened (queued to started ends
/// there). A week is covered when a run span of the dispatcher or a start falls into it.
#[must_use]
pub fn weekly(
    history: &History,
    week_starts: &[OffsetDateTime],
    end: OffsetDateTime,
) -> QueueWaits {
    let end_ms = ms_of(end);
    let bounds: Vec<(i64, i64)> = week_starts
        .iter()
        .enumerate()
        .map(|(i, &start)| {
            let until = week_starts.get(i + 1).map_or(end_ms, |&next| ms_of(next));
            (ms_of(start), until)
        })
        .collect();
    let weeks = week_starts
        .iter()
        .zip(&bounds)
        .map(|(&start, &(from, until))| {
            let mut waits: Vec<u64> = history
                .waits
                .iter()
                .filter(|w| w.at >= from && w.at < until)
                .map(|w| w.ms / 1_000)
                .collect();
            let covered =
                !waits.is_empty() || history.up.iter().any(|s| s.from < until && s.to >= from);
            let longest = waits.iter().copied().max();
            QueueWeek {
                start,
                covered,
                runs: u32::try_from(waits.len()).unwrap_or(u32::MAX),
                median_secs: median(&mut waits),
                longest_secs: longest,
            }
        })
        .collect();
    QueueWaits { weeks }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;
    use time::macros::datetime;

    const MIN: i64 = 60_000;

    fn ms(at: OffsetDateTime) -> i64 {
        ms_of(at)
    }

    /// Three Monday weeks from 2026-10-19 (UTC), ending 2026-11-09.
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
    fn aggregates_waits_per_week() {
        let (starts, end) = weeks();
        let mut h = History::default();
        h.record(ms(datetime!(2026-10-19 09:00 UTC)), 60_000);
        h.record(ms(datetime!(2026-10-20 09:00 UTC)), 180_000);
        h.record(ms(datetime!(2026-10-25 23:59 UTC)), 600_000);
        h.record(ms(datetime!(2026-11-08 10:00 UTC)), 30_000);
        let w = weekly(&h, &starts, end).weeks;
        assert_eq!(w.len(), 3);
        assert_eq!(
            (w[0].runs, w[0].median_secs, w[0].longest_secs),
            (3, Some(180), Some(600))
        );
        assert_eq!((w[2].runs, w[2].median_secs), (1, Some(30)));
        assert_eq!(w[1].start, starts[1]);
    }

    #[test]
    fn even_count_takes_the_mean_of_the_middle_two() {
        let (starts, end) = weeks();
        let mut h = History::default();
        for (hour, secs) in [(9, 60), (10, 120), (11, 300), (12, 600)] {
            h.record(
                ms(datetime!(2026-10-21 00:00 UTC)) + hour * 60 * MIN,
                secs * 1_000,
            );
        }
        assert_eq!(weekly(&h, &starts, end).weeks[0].median_secs, Some(210));
    }

    #[test]
    fn a_week_without_the_dispatcher_has_no_data() {
        let (starts, end) = weeks();
        let mut h = History::default();
        // Ran only in the third week.
        h.alive(ms(datetime!(2026-11-03 08:00 UTC)));
        h.alive(ms(datetime!(2026-11-03 08:20 UTC)));
        let w = weekly(&h, &starts, end).weeks;
        assert!(
            !w[0].covered && !w[1].covered,
            "no zero for weeks it did not run"
        );
        assert!(w[2].covered);
        assert_eq!(
            (w[2].runs, w[2].median_secs),
            (0, None),
            "ran, but nothing waited"
        );
    }

    #[test]
    fn empty_history_covers_nothing() {
        let (starts, end) = weeks();
        let w = weekly(&History::default(), &starts, end).weeks;
        assert!(
            w.iter()
                .all(|w| !w.covered && w.runs == 0 && w.median_secs.is_none())
        );
        assert!(weekly(&History::default(), &[], end).weeks.is_empty());
    }

    #[test]
    fn a_span_across_weeks_covers_each_of_them() {
        let (starts, end) = weeks();
        let mut h = History::default();
        let from = ms(datetime!(2026-10-25 23:00 UTC));
        h.alive(from);
        let mut t = from;
        while t < ms(datetime!(2026-11-02 01:00 UTC)) {
            t += 10 * MIN;
            h.alive(t);
        }
        assert_eq!(h.up.len(), 1, "a steady run is one span");
        let w = weekly(&h, &starts, end).weeks;
        assert!(w.iter().all(|w| w.covered));
    }

    #[test]
    fn a_long_silence_starts_a_new_span() {
        let mut h = History::default();
        h.alive(0);
        h.alive(GAP_MS);
        h.alive(GAP_MS * 3);
        assert_eq!(
            h.up,
            [
                Span {
                    from: 0,
                    to: GAP_MS
                },
                Span {
                    from: GAP_MS * 3,
                    to: GAP_MS * 3
                }
            ]
        );
    }

    #[test]
    fn starts_outside_the_window_are_left_out() {
        let (starts, end) = weeks();
        let mut h = History::default();
        h.record(ms(datetime!(2026-10-18 23:59 UTC)), 1_000);
        h.record(ms(end), 1_000);
        let w = weekly(&h, &starts, end).weeks;
        assert!(w.iter().all(|w| w.runs == 0));
    }

    #[test]
    fn prune_drops_old_entries_and_caps_the_lists() {
        let now = KEEP_MS * 2;
        let mut h = History::default();
        h.record(now - KEEP_MS - 1, 5);
        h.record(now - 1, 7);
        h.prune(now);
        assert_eq!(h.waits, [Wait { at: now - 1, ms: 7 }]);
        assert_eq!(h.up.len(), 1);
        for i in 0..(MAX_WAITS + 3) {
            h.waits.push(Wait {
                at: now,
                ms: i as u64,
            });
        }
        h.prune(now);
        assert_eq!(h.waits.len(), MAX_WAITS);
        assert_eq!(h.waits.last().map(|w| w.ms), Some((MAX_WAITS + 2) as u64));
    }

    #[test]
    fn saves_and_loads_and_tolerates_a_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), History::default());
        let mut h = History::default();
        h.record(1_000, 2_000);
        save(dir.path(), &h).unwrap();
        assert_eq!(load(dir.path()), h);
        std::fs::write(path_in(dir.path()), "{broken").unwrap();
        assert_eq!(load(dir.path()), History::default());
    }
}
