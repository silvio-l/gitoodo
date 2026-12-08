//! Consent, install id, counting, the offline queue and its caps. No I/O except the own state
//! file (`usage.json` in the app config dir, never part of a settings export or backup) and no
//! network: the app's loop takes batches from here and confirms what was sent.
//!
//! Rules:
//! - Nothing is recorded before a stored yes: "Finish" on the last onboarding step with the switch
//!   on (its default) or the switch in Settings. Setup events wait in memory
//!   ([`OnboardingBuffer`]) while the choice is open; a yes queues them, a no drops them. An
//!   install without a stored choice (`None`) sends nothing; the default is never assumed here.
//! - The install id is random, created at the yes and deleted at a no; a later yes creates a new
//!   one. It is used for nothing else (the feedback relay has its own).
//! - A no clears the queue, the counts and the held events at once and invalidates batches that
//!   are already on their way.

use super::buffer::OnboardingBuffer;
use super::taxonomy::{Event, Forge, Hit, Milestone};
use crate::store::StoreError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// File name in the app config dir.
pub const FILE: &str = "usage.json";
/// At most this many hits wait; the oldest go first.
pub const MAX_QUEUE: usize = 500;
/// At most this many hits per request.
pub const BATCH: usize = 100;
/// Hits older than this are dropped: Matomo accepts a past time (`cdt`) without an auth token
/// only within 24 hours.
pub const MAX_AGE_SECS: i64 = 23 * 3600;

/// The random install id and when it was created (the yes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Install {
    id: String,
    since: i64,
}

impl Install {
    /// For tests and the payload builder; the app creates installs only through consent.
    #[must_use]
    pub const fn new(id: String, since: i64) -> Self {
        Self { id, since }
    }

    fn create(since: i64) -> Option<Self> {
        let mut bytes = [0_u8; 8];
        getrandom::fill(&mut bytes).ok()?;
        Some(Self {
            id: hex(&bytes),
            since,
        })
    }

    /// 16 lower-case hex digits.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Unix seconds of the consent.
    #[must_use]
    pub const fn since(&self) -> i64 {
        self.since
    }

    fn valid(&self) -> bool {
        self.id.len() == 16 && self.id.bytes().all(|b| b.is_ascii_hexdigit())
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// A random number for Matomo's cache buster.
#[must_use]
pub fn rand() -> u32 {
    let mut bytes = [0_u8; 4];
    getrandom::fill(&mut bytes).ok();
    u32::from_le_bytes(bytes)
}

/// One waiting hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    pub hit: Hit,
    /// Unix seconds.
    pub at: i64,
    /// The count of a counted event.
    pub value: Option<u32>,
    seq: u64,
}

impl Queued {
    #[must_use]
    pub const fn new(hit: Hit, at: i64, value: Option<u32>) -> Self {
        Self {
            hit,
            at,
            value,
            seq: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredHit {
    at: i64,
    category: String,
    action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct UsageFile {
    /// `None` = not asked yet.
    consent: Option<bool>,
    install: Option<Install>,
    /// Local date (`YYYY-MM-DD`) of the last daily hit.
    last_alive: Option<String>,
    /// Service activity before this time (unix ms) was already looked at.
    watermark_ms: Option<i64>,
    milestones: BTreeSet<Milestone>,
    /// Account ids already reported as connected.
    accounts_seen: BTreeSet<String>,
    /// Probed forge type per account id (Forgejo or Gitea).
    flavors: BTreeMap<String, Forge>,
    queue: Vec<StoredHit>,
}

/// Hits taken for one request.
#[derive(Debug, Clone)]
pub struct Batch {
    pub generation: u64,
    pub install: Install,
    pub hits: Vec<Queued>,
}

#[derive(Debug)]
pub struct Tracker {
    path: Option<PathBuf>,
    file: UsageFile,
    queue: VecDeque<Queued>,
    next_seq: u64,
    counts: BTreeMap<Hit, (u32, i64)>,
    held: OnboardingBuffer,
    /// False without a site id or under a hard stop: nothing is recorded or sent.
    enabled: bool,
    generation: u64,
    dirty: bool,
}

impl Tracker {
    /// Loads the state from `dir`; an unreadable file starts over (never fatal).
    #[must_use]
    pub fn open(dir: &Path, enabled: bool) -> Self {
        let path = dir.join(FILE);
        let file = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<UsageFile>(&bytes).unwrap_or_else(|_| {
                tracing::warn!("usage statistics state unreadable; starting over");
                UsageFile::default()
            }),
            Err(_) => UsageFile::default(),
        };
        let mut tracker = Self::with(Some(path), file, enabled);
        tracker.load_queue();
        tracker
    }

    /// Without a state file (tests, hard stop).
    #[must_use]
    pub fn memory(enabled: bool) -> Self {
        Self::with(None, UsageFile::default(), enabled)
    }

    fn with(path: Option<PathBuf>, mut file: UsageFile, enabled: bool) -> Self {
        if file.install.as_ref().is_some_and(|i| !i.valid()) || file.consent != Some(true) {
            file.install = None;
        }
        Self {
            path,
            file,
            queue: VecDeque::new(),
            next_seq: 1,
            counts: BTreeMap::new(),
            held: OnboardingBuffer::default(),
            enabled,
            generation: 0,
            dirty: false,
        }
    }

    fn load_queue(&mut self) {
        let stored = std::mem::take(&mut self.file.queue);
        for s in stored {
            // Only hits of this build's taxonomy are sent again.
            if let Some(hit) = Hit::lookup(&s.category, &s.action, s.name.as_deref()) {
                self.push(Queued::new(hit, s.at, s.value));
            }
        }
        if self.file.consent != Some(true) {
            self.queue.clear();
        }
    }

    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// The stored choice; `None` = not asked yet.
    #[must_use]
    pub const fn consent(&self) -> Option<bool> {
        self.file.consent
    }

    fn sending(&self) -> bool {
        self.enabled && self.file.consent == Some(true)
    }

    /// Stores the choice. Yes: a new install id if there is none, held events are queued.
    /// No: install id, queue, counts, held events and first times are deleted at once.
    pub fn set_consent(&mut self, on: bool, now: OffsetDateTime) {
        let at = now.unix_timestamp();
        if on {
            if self.file.consent != Some(true) || self.file.install.is_none() {
                self.file.install = Install::create(at);
                self.file.watermark_ms = Some(at * 1000);
            }
            self.file.consent = Some(true);
            for (event, when) in self.held.take() {
                self.record(event, when);
            }
        } else {
            self.file = UsageFile {
                consent: Some(false),
                ..UsageFile::default()
            };
            self.queue.clear();
            self.counts.clear();
            self.held.clear();
            self.generation += 1;
        }
        self.dirty = true;
    }

    /// Records `event`: queued or counted after a yes, held while undecided (setup events only),
    /// dropped otherwise.
    pub fn track(&mut self, event: Event, now: OffsetDateTime) {
        if !self.enabled {
            return;
        }
        let at = now.unix_timestamp();
        match self.file.consent {
            Some(true) => self.record(event, at),
            None if event.held() => self.held.push(event, at),
            _ => {}
        }
    }

    fn record(&mut self, event: Event, at: i64) {
        if event.counted() {
            let entry = self.counts.entry(event.hit()).or_insert((0, at));
            entry.0 = entry.0.saturating_add(1);
        } else {
            self.push(Queued::new(event.hit(), at, None));
        }
        if let Some(milestone) = event.milestone() {
            self.reach(milestone, at);
        }
    }

    fn reach(&mut self, milestone: Milestone, at: i64) {
        if self.file.milestones.insert(milestone) {
            self.push(Queued::new(Event::Milestone { milestone }.hit(), at, None));
        }
    }

    /// Marks a first time that has no event of its own (a question seen).
    pub fn milestone(&mut self, milestone: Milestone, now: OffsetDateTime) {
        if self.sending() {
            self.reach(milestone, now.unix_timestamp());
        }
    }

    fn push(&mut self, mut queued: Queued) {
        if self.queue.len() >= MAX_QUEUE {
            self.queue.pop_front();
        }
        queued.seq = self.next_seq;
        self.next_seq += 1;
        self.queue.push_back(queued);
        self.dirty = true;
    }

    /// Moves the counted events into the queue, one hit per kind with its count.
    pub fn flush_counts(&mut self) {
        for (hit, (count, at)) in std::mem::take(&mut self.counts) {
            self.push(Queued::new(hit, at, Some(count)));
        }
    }

    /// The next hits to send, oldest first; too old ones are dropped first. `None` when there is
    /// nothing to send or sending is off.
    pub fn batch(&mut self, now: OffsetDateTime) -> Option<Batch> {
        if !self.sending() {
            return None;
        }
        let oldest = now.unix_timestamp() - MAX_AGE_SECS;
        let before = self.queue.len();
        self.queue.retain(|q| q.at >= oldest);
        if self.queue.len() != before {
            self.dirty = true;
        }
        let install = self.file.install.clone()?;
        if self.queue.is_empty() {
            return None;
        }
        Some(Batch {
            generation: self.generation,
            install,
            hits: self.queue.iter().take(BATCH).cloned().collect(),
        })
    }

    /// Removes the hits of `batch` after a successful request. A batch from before a no is
    /// ignored (its hits are gone already).
    pub fn confirm(&mut self, batch: &Batch) {
        if batch.generation != self.generation {
            return;
        }
        let last = batch.hits.last().map_or(0, |q| q.seq);
        self.queue.retain(|q| q.seq > last);
        self.dirty = true;
    }

    /// Whether `batch` is still wanted (no "no" since it was taken).
    #[must_use]
    pub fn current(&self, batch: &Batch) -> bool {
        batch.generation == self.generation && self.sending()
    }

    /// The daily hit, once per local date.
    pub fn alive(&mut self, today: time::Date, now: OffsetDateTime) {
        let day = today.to_string();
        if self.sending() && self.file.last_alive.as_deref() != Some(day.as_str()) {
            self.file.last_alive = Some(day);
            self.record(Event::Alive, now.unix_timestamp());
        }
    }

    /// Reports accounts not seen since the yes; `present` = (account id, forge type).
    pub fn accounts(&mut self, present: &[(String, Forge)], now: OffsetDateTime) {
        if !self.sending() {
            return;
        }
        let at = now.unix_timestamp();
        let mut first = self.file.accounts_seen.is_empty();
        for (id, forge) in present {
            if self.file.accounts_seen.insert(id.clone()) {
                self.record(
                    Event::AccountConnected {
                        forge: *forge,
                        first,
                    },
                    at,
                );
                first = false;
            }
        }
        let ids: BTreeSet<&String> = present.iter().map(|(id, _)| id).collect();
        self.file.accounts_seen.retain(|id| ids.contains(id));
        self.file.flavors.retain(|id, _| ids.contains(id));
    }

    /// Probed forge types per account id.
    #[must_use]
    pub const fn flavors(&self) -> &BTreeMap<String, Forge> {
        &self.file.flavors
    }

    pub fn set_flavor(&mut self, account: String, forge: Forge) {
        if self.sending() {
            self.file.flavors.insert(account, forge);
            self.dirty = true;
        }
    }

    /// Service activity up to this time (unix ms) was looked at already.
    #[must_use]
    pub const fn watermark(&self) -> Option<i64> {
        self.file.watermark_ms
    }

    pub fn set_watermark(&mut self, ms: i64) {
        if self.sending() {
            self.file.watermark_ms = Some(ms);
            self.dirty = true;
        }
    }

    /// The install id, only while the statistics are on.
    #[must_use]
    pub fn install(&self) -> Option<&Install> {
        self.file.install.as_ref().filter(|_| self.sending())
    }

    /// Hits waiting (tests and diagnostics).
    #[must_use]
    pub fn queued(&self) -> Vec<Queued> {
        self.queue.iter().cloned().collect()
    }

    /// Events held while the choice is open.
    #[must_use]
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Writes the state file if something changed. Counts not yet flushed stay in memory.
    ///
    /// # Errors
    /// Encoding or I/O failure.
    pub fn save(&mut self) -> Result<(), StoreError> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        if !self.dirty {
            return Ok(());
        }
        let mut file = self.file.clone();
        file.queue = self
            .queue
            .iter()
            .map(|q| StoredHit {
                at: q.at,
                category: q.hit.category.to_owned(),
                action: q.hit.action.to_owned(),
                name: q.hit.name.map(str::to_owned),
                value: q.value,
            })
            .collect();
        crate::store::fsutil::write_atomic(path, &serde_json::to_vec(&file)?)?;
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::taxonomy::{OnboardingStep, StepMove, View};

    fn at(secs: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000 + secs).unwrap()
    }

    fn step(step: OnboardingStep) -> Event {
        Event::OnboardingStep {
            step,
            how: StepMove::Shown,
            replay: false,
        }
    }

    const BOARD: Event = Event::ViewOpened { view: View::Board };

    #[test]
    fn nothing_is_recorded_before_a_yes() {
        let mut t = Tracker::memory(true);
        t.track(BOARD, at(0));
        t.track(Event::Start, at(0));
        t.flush_counts();
        assert!(t.queued().is_empty());
        assert!(t.batch(at(1)).is_none());
        assert!(t.install().is_none());
    }

    #[test]
    fn setup_events_wait_for_the_choice_and_go_out_in_order_after_a_yes() {
        let mut t = Tracker::memory(true);
        t.track(step(OnboardingStep::Language), at(0));
        t.track(step(OnboardingStep::Mode), at(5));
        t.track(BOARD, at(6)); // not a setup event: dropped
        assert_eq!(t.held(), 2);
        t.set_consent(true, at(10));
        let batch = t.batch(at(11)).unwrap();
        let names: Vec<_> = batch.hits.iter().map(|q| (q.hit.name, q.at)).collect();
        assert_eq!(
            names,
            [
                (Some("language"), at(0).unix_timestamp()),
                (Some("mode"), at(5).unix_timestamp())
            ]
        );
        assert_eq!(batch.install.since(), at(10).unix_timestamp());
        assert_eq!(batch.install.id().len(), 16);
    }

    #[test]
    fn a_no_drops_the_held_events() {
        let mut t = Tracker::memory(true);
        t.track(step(OnboardingStep::Language), at(0));
        t.set_consent(false, at(1));
        assert_eq!(t.held(), 0);
        t.track(step(OnboardingStep::Mode), at(2));
        assert_eq!(t.held(), 0, "after a no nothing is held");
        assert!(t.batch(at(3)).is_none());
    }

    #[test]
    fn opting_out_stops_at_once_and_voids_batches_in_flight() {
        let mut t = Tracker::memory(true);
        t.set_consent(true, at(0));
        t.track(Event::Start, at(1));
        t.track(BOARD, at(2));
        let in_flight = t.batch(at(3)).unwrap();
        t.set_consent(false, at(4));
        assert!(!t.current(&in_flight));
        assert!(t.queued().is_empty());
        t.flush_counts();
        assert!(t.queued().is_empty(), "counts are cleared too");
        assert!(t.install().is_none());
        t.track(Event::Start, at(5));
        assert!(t.batch(at(6)).is_none());
        // Confirming the void batch changes nothing.
        t.confirm(&in_flight);
        assert!(t.queued().is_empty());
    }

    #[test]
    fn a_renewed_yes_gets_a_new_install_id() {
        let mut t = Tracker::memory(true);
        t.set_consent(true, at(0));
        let first = t.install().unwrap().clone();
        t.set_consent(true, at(5));
        assert_eq!(t.install(), Some(&first), "a repeated yes keeps the id");
        t.set_consent(false, at(10));
        t.set_consent(true, at(20));
        let second = t.install().unwrap();
        assert_ne!(second.id(), first.id());
        assert_eq!(second.since(), at(20).unix_timestamp());
    }

    #[test]
    fn counted_events_go_out_as_one_hit_with_the_count() {
        let mut t = Tracker::memory(true);
        t.set_consent(true, at(0));
        for _ in 0..3 {
            t.track(BOARD, at(1));
        }
        t.flush_counts();
        let q = t.queued();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].value, Some(3));
    }

    #[test]
    fn the_queue_is_capped_batched_and_aged() {
        let mut t = Tracker::memory(true);
        t.set_consent(true, at(0));
        for i in 0..(MAX_QUEUE as i64 + 10) {
            t.track(Event::Start, at(i));
        }
        assert_eq!(t.queued().len(), MAX_QUEUE);
        let batch = t.batch(at(MAX_QUEUE as i64 + 10)).unwrap();
        assert_eq!(batch.hits.len(), BATCH);
        t.confirm(&batch);
        assert_eq!(t.queued().len(), MAX_QUEUE - BATCH);
        // A day later everything waiting is too old for Matomo and is dropped.
        assert!(t.batch(at(MAX_AGE_SECS + 1_000)).is_none());
        assert!(t.queued().is_empty());
    }

    #[test]
    fn first_times_are_sent_once() {
        let mut t = Tracker::memory(true);
        t.set_consent(true, at(0));
        t.track(Event::WorkerStarted, at(1));
        t.track(Event::WorkerStarted, at(2));
        t.milestone(Milestone::FirstQuestionSeen, at(3));
        t.milestone(Milestone::FirstQuestionSeen, at(4));
        let milestones: Vec<_> = t
            .queued()
            .into_iter()
            .filter(|q| q.hit.category == "milestone")
            .map(|q| q.hit.action)
            .collect();
        assert_eq!(milestones, ["first_worker_started", "first_question_seen"]);
    }

    #[test]
    fn accounts_are_reported_once_and_the_first_is_marked() {
        let mut t = Tracker::memory(true);
        t.set_consent(true, at(0));
        let present = [
            ("a".to_owned(), Forge::GitHub),
            ("b".to_owned(), Forge::Forgejo),
        ];
        t.accounts(&present, at(1));
        t.accounts(&present, at(2));
        let actions: Vec<_> = t
            .queued()
            .into_iter()
            .map(|q| (q.hit.action, q.hit.name))
            .collect();
        assert_eq!(
            actions,
            [
                ("first_connected", Some("github")),
                ("connected", Some("forgejo"))
            ]
        );
    }

    #[test]
    fn a_hard_stop_records_nothing() {
        let mut t = Tracker::memory(false);
        t.track(step(OnboardingStep::Language), at(0));
        t.set_consent(true, at(1));
        t.track(Event::Start, at(2));
        assert_eq!(t.held(), 0);
        assert!(t.queued().is_empty());
        assert!(t.batch(at(3)).is_none());
    }

    #[test]
    fn the_state_survives_a_restart_without_foreign_hits() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Tracker::open(dir.path(), true);
        t.set_consent(true, at(0));
        t.track(Event::Start, at(1));
        t.save().unwrap();
        let id = t.install().unwrap().id().to_owned();

        // An edited file with a hit outside the taxonomy loses that hit.
        let path = dir.path().join(FILE);
        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw["queue"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "at": 1_800_000_002_i64, "category": "view", "action": "open", "name": "acme/secret"
            }));
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();

        let again = Tracker::open(dir.path(), true);
        assert_eq!(again.consent(), Some(true));
        assert_eq!(again.install().map(Install::id), Some(id.as_str()));
        assert_eq!(again.queued().len(), 1);
    }

    #[test]
    fn the_install_id_stays_out_of_the_settings_export() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Tracker::open(dir.path(), true);
        t.set_consent(true, at(0));
        t.save().unwrap();
        let id = t.install().unwrap().id().to_owned();
        let export =
            crate::store::transfer::export_settings(&crate::store::Settings::default()).unwrap();
        let text = String::from_utf8(export).unwrap();
        assert!(!text.contains(&id));
        assert!(!text.contains("usage"));
    }
}
