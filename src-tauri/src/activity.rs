//! Recent activity of the background services for the status page (#519). Reads the
//! records the classifier and the dispatcher write under the shared state folder; no network.

use gitoodo_core::activity::{Component, Event, Record, path_in, read_recent};
use serde::Serialize;
use time::OffsetDateTime;

/// Records per component handed to the app; enough for the last error and recent starts.
const RECENT: usize = 100;

#[derive(Debug, Serialize)]
pub struct ServiceActivity {
    pub classifier: Vec<Record>,
    pub dispatcher: Vec<Record>,
}

/// The newest records of both services, oldest first. Missing files are no activity.
#[tauri::command]
pub async fn service_activity() -> ServiceActivity {
    tauri::async_runtime::spawn_blocking(|| {
        let Ok(dir) = gitoodo_core::paths::state_dir() else {
            return ServiceActivity {
                classifier: Vec::new(),
                dispatcher: Vec::new(),
            };
        };
        ServiceActivity {
            classifier: read_recent(&path_in(&dir, Component::Classifier), RECENT),
            dispatcher: read_recent(&path_in(&dir, Component::Dispatcher), RECENT),
        }
    })
    .await
    .unwrap_or(ServiceActivity {
        classifier: Vec::new(),
        dispatcher: Vec::new(),
    })
}

/// Hours the status page's history covers: one bucket per clock hour, the current one last.
const HISTORY_HOURS: i64 = 24;

/// What one service did in one hour, counted from its activity records.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HourCounts {
    /// Polls the classifier finished.
    pub polls: u32,
    /// Workers the dispatcher started.
    pub starts: u32,
    /// Worker machines' branches the main host pushed.
    pub delivered: u32,
    /// Starts the dispatcher refused, deliveries that failed.
    pub refused: u32,
    /// Other failures (an account that could not be read, ...).
    pub errors: u32,
    /// Times the service started.
    pub restarts: u32,
}

/// One service's last [`HISTORY_HOURS`] hours.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ComponentHistory {
    /// Unix seconds of the oldest record kept, so the page knows how far back it reaches;
    /// `None` without records.
    pub since: Option<i64>,
    /// Oldest hour first, the current hour last.
    pub hours: Vec<HourCounts>,
}

/// The services' history for the status page: counts per clock hour of the last day.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ServiceHistory {
    /// Unix hour (Unix seconds / 3600) of the first bucket.
    pub first_hour: i64,
    pub classifier: ComponentHistory,
    pub dispatcher: ComponentHistory,
}

/// Counts `records` into the hours from `first_hour` on; older and future records are skipped.
fn history_of(records: &[Record], first_hour: i64) -> ComponentHistory {
    let mut hours = vec![HourCounts::default(); HISTORY_HOURS as usize];
    for record in records {
        let Ok(index) = usize::try_from(record.at.unix_timestamp().div_euclid(3600) - first_hour)
        else {
            continue;
        };
        let Some(hour) = hours.get_mut(index) else {
            continue;
        };
        let slot = match record.event {
            Event::Started => &mut hour.restarts,
            Event::Poll { .. } => &mut hour.polls,
            Event::WorkerStarted { .. } => &mut hour.starts,
            Event::Delivered { .. } => &mut hour.delivered,
            Event::StartRefused { .. } => &mut hour.refused,
            Event::Error { .. } => &mut hour.errors,
        };
        *slot = slot.saturating_add(1);
    }
    ComponentHistory {
        since: records.first().map(|r| r.at.unix_timestamp()),
        hours,
    }
}

/// Both services' history for the hours up to the one holding `now` (Unix seconds).
fn history_at(classifier: &[Record], dispatcher: &[Record], now: i64) -> ServiceHistory {
    let first_hour = now.div_euclid(3600) - (HISTORY_HOURS - 1);
    ServiceHistory {
        first_hour,
        classifier: history_of(classifier, first_hour),
        dispatcher: history_of(dispatcher, first_hour),
    }
}

/// The last day of both services, counted per hour, for the status page's history; the records
/// are read whole (each file holds about a day). Missing files are no activity.
#[tauri::command]
pub async fn service_history() -> ServiceHistory {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    tauri::async_runtime::spawn_blocking(move || {
        let (classifier, dispatcher) = match gitoodo_core::paths::state_dir() {
            Ok(dir) => (
                read_recent(&path_in(&dir, Component::Classifier), usize::MAX),
                read_recent(&path_in(&dir, Component::Dispatcher), usize::MAX),
            ),
            Err(_) => (Vec::new(), Vec::new()),
        };
        history_at(&classifier, &dispatcher, now)
    })
    .await
    .unwrap_or_else(|_| history_at(&[], &[], now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::activity::Cause;
    use time::Duration;

    fn record(component: Component, event: Event, at: OffsetDateTime) -> Record {
        let mut record = Record::new(component, event);
        record.at = at;
        record
    }

    #[test]
    fn history_counts_each_event_in_its_hour_and_skips_older_ones() {
        let now = OffsetDateTime::from_unix_timestamp(1_795_514_400 + 1_800).unwrap();
        let poll = Event::Poll {
            repos: 1,
            classified: 0,
            unclassified: 0,
            labels_set: Vec::new(),
            notes: Vec::new(),
        };
        let classifier = [
            record(
                Component::Classifier,
                poll.clone(),
                now - Duration::hours(30),
            ),
            record(
                Component::Classifier,
                poll.clone(),
                now - Duration::hours(2),
            ),
            record(Component::Classifier, poll, now),
            record(
                Component::Classifier,
                Event::Error {
                    account: None,
                    message: "the server is unreachable".into(),
                    cause: Cause::Network,
                },
                now,
            ),
        ];
        let started = Event::WorkerStarted {
            issue: "a/o/r#1".into(),
            worker: "w".into(),
        };
        let dispatcher = [
            record(
                Component::Dispatcher,
                Event::Started,
                now - Duration::hours(23),
            ),
            record(
                Component::Dispatcher,
                started.clone(),
                now - Duration::minutes(10),
            ),
            record(Component::Dispatcher, started, now),
            record(
                Component::Dispatcher,
                Event::Started,
                now + Duration::hours(2),
            ),
        ];
        let history = history_at(&classifier, &dispatcher, now.unix_timestamp());
        assert_eq!(history.first_hour, now.unix_timestamp() / 3600 - 23);
        assert_eq!(history.classifier.hours.len(), 24);
        let last = history.classifier.hours[23];
        assert_eq!((last.polls, last.errors), (1, 1));
        assert_eq!(history.classifier.hours[21].polls, 1);
        let polls: u32 = history.classifier.hours.iter().map(|h| h.polls).sum();
        assert_eq!(polls, 2, "the record from 30 hours ago is outside the day");
        assert_eq!(
            history.classifier.since,
            Some((now - Duration::hours(30)).unix_timestamp())
        );
        assert_eq!(history.dispatcher.hours[23].starts, 2);
        assert_eq!(history.dispatcher.hours[0].restarts, 1);
        let restarts: u32 = history.dispatcher.hours.iter().map(|h| h.restarts).sum();
        assert_eq!(restarts, 1, "a record from the future is skipped");
    }

    #[test]
    fn history_without_records_has_empty_hours() {
        let history = history_at(&[], &[], 1_795_514_400);
        assert_eq!(history.dispatcher.since, None);
        assert!(
            history
                .dispatcher
                .hours
                .iter()
                .all(|h| *h == HourCounts::default())
        );
    }
}
