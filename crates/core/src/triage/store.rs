//! What triage remembers (`<state dir>/triage.json`, no secrets, no issue text): per repository
//! since when it triages, per open issue the fingerprint it last read and what it set, and the
//! calls spent today per repository and account (the daily budget).

use super::fingerprint::Fingerprint;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// File name in the state directory.
pub const FILE: &str = "triage.json";

/// How triage ended for one reading of an issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Open before triage was switched on for the repository: read, not triaged.
    Baseline,
    /// Triaged; the effects are on the forge.
    Triaged,
    /// The agent gave no valid answer twice (or failed): given up for this text.
    Failed,
    /// Skipped for good for this text (written by Gitoodo, fully labelled by a person).
    Skipped,
}

/// One issue as triage last saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(flatten)]
    pub fingerprint: Fingerprint,
    pub outcome: Outcome,
    /// Unix seconds.
    pub at: i64,
    /// The labels triage set on the issue (actual names). A label of the same kind that is not
    /// in this list was set by a person and is never replaced; one triage set that is gone now
    /// was removed by a person and is not set again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// The id of triage's open question on the issue, if it asked one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// The issue the open duplicate question names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicate_of: Option<u64>,
    /// Read from the older issues (open before triage started, [`Outcome::Baseline`]) by the
    /// pass over them (#1471): counts as checked in [`BacklogProgress`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub backlog: bool,
}

/// The calls of one day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spend {
    /// `YYYY-MM-DD` (UTC).
    pub day: String,
    /// `account/owner/repo` -> calls.
    pub repos: BTreeMap<String, u32>,
    /// account id -> calls.
    pub accounts: BTreeMap<String, u32>,
    /// Repositories whose used-up budget was logged today, so it is logged once a day.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub exhausted: std::collections::BTreeSet<String>,
    /// `account/owner/repo#n` -> calls today (the repeat guard, [`super::ISSUE_CALLS_PER_DAY`]).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub issues: BTreeMap<String, u32>,
}

/// The calls of the current hour (UTC) across all repositories: the runaway guard
/// ([`super::RUNAWAY_CALLS_PER_HOUR`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pace {
    /// Unix seconds / 3600.
    pub hour: i64,
    pub calls: u32,
    /// Unix seconds since when every hour in a row reached the bound; 0 while none did.
    #[serde(skip_serializing_if = "is_zero")]
    pub since: i64,
}

const fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl Pace {
    /// Since when triage runs away at `now` (seconds): this hour or the one before reached the
    /// bound, and every one before them since then; `None` otherwise.
    #[must_use]
    pub const fn runaway_since(&self, now: i64) -> Option<i64> {
        let hour = now.div_euclid(3_600);
        let tripped = self.calls >= super::RUNAWAY_CALLS_PER_HOUR;
        if self.since == 0 || hour - self.hour > 1 || (hour - self.hour == 1 && !tripped) {
            None
        } else {
            Some(self.since)
        }
    }
}

/// Whether a call may be made ([`Store::take_call`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    /// Taken.
    Call,
    /// The cap of the repository or the account is used up for today.
    Budget,
    /// The issue had its calls for today (the repeat guard); `first` when it just reached them.
    Repeat { first: bool },
    /// The hour's calls reached the runaway bound; `first` when this hour just reached it.
    Runaway { first: bool },
}

/// The limits of one call: today's cap of the repository and of the account (`None`: no cap).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub repo: Option<u32>,
    pub account: Option<u32>,
}

/// The store's schema: a file of an older one is brought up to it on [`Store::load`].
/// 1: the one-time backfill of size and priority on every open issue ([`Store::backfill`]).
pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// The file's [`SCHEMA`]; absent in a file of before (0).
    #[serde(default)]
    pub schema: u32,
    /// `account/owner/repo` -> unix seconds since when triage runs there.
    pub since: BTreeMap<String, i64>,
    /// `account/owner/repo#n` -> the issue's record.
    pub issues: BTreeMap<String, Record>,
    pub spend: Spend,
    /// The runaway guard.
    #[serde(skip_serializing_if = "pace_unused")]
    pub pace: Pace,
    /// What the status page shows (`crate::step_status`).
    pub pulse: crate::step_status::Pulse,
    /// `account/owner/repo` -> the issues triage would still take up after the last pass, in the
    /// order it takes them, for the queue in the app (`IssueModel::triage_waiting`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pending: BTreeMap<String, Pending>,
    /// `account/owner/repo` -> how far the pass over the older issues got (#1471); absent where
    /// it is switched off.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub backlog: BTreeMap<String, BacklogProgress>,
    /// Agent (`claude_code`, `codex`, `gemini`) -> why its last call failed for every issue (not
    /// signed in, at its limit, the model or the CLI unsupported) and until when triage passes
    /// it over for the next agent (#1407).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub passed_over: BTreeMap<String, PassedOver>,
    /// `account/owner/repo` -> the one-time backfill runs there: every open issue gets the size
    /// and priority it lacks without the daily cap (the repeat and runaway guards and the usage
    /// threshold still hold). Set for every repository triage ran on when the file came from
    /// before [`SCHEMA`] 1; cleared by the pass that finds nothing left to label.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub backfill: std::collections::BTreeSet<String>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            since: BTreeMap::new(),
            issues: BTreeMap::new(),
            spend: Spend::default(),
            pace: Pace::default(),
            pulse: crate::step_status::Pulse::default(),
            pending: BTreeMap::new(),
            backlog: BTreeMap::new(),
            passed_over: BTreeMap::new(),
            backfill: std::collections::BTreeSet::new(),
        }
    }
}

/// An agent triage passes over for now ([`Store::passed_over`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PassedOver {
    /// The call's error code (`login`, `limit`, `model`, `unsupported`).
    pub reason: String,
    /// The model of that call: another model chosen in the settings is tried at once.
    pub model: String,
    /// Unix seconds until it is passed over.
    pub until: i64,
}

impl Store {
    /// Reconcile a saved Codex login fault even when there is no issue for triage to call on.
    pub async fn recheck_codex_login(&mut self, agent: &dyn super::agent::Agent) -> bool {
        let fault = self.pulse.fault.as_ref().is_some_and(|f| {
            f.kind == crate::step_status::FaultKind::Failing && f.detail == "login:codex"
        });
        let held = self
            .passed_over
            .get("codex")
            .is_some_and(|p| p.reason == "login");
        if !(fault || held) || !agent.codex_signed_in().await {
            return false;
        }
        if fault {
            self.pulse.fault = None;
        }
        if held {
            self.passed_over.remove("codex");
        }
        true
    }

    /// Why `agent` is passed over at `now` with `model` as its triage model; `None` when it may
    /// be called.
    #[must_use]
    pub fn passed_over_at(&self, agent: &str, model: &str, now: i64) -> Option<&PassedOver> {
        self.passed_over
            .get(agent)
            .filter(|p| now < p.until && (p.reason != "model" || p.model == model))
    }
}

/// How far the pass over a repository's older issues got.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BacklogProgress {
    /// Older issues checked: triaged, or passed over for good (written by Gitoodo, labelled by a
    /// person).
    pub done: u32,
    /// Older issues still to check.
    pub left: u32,
    /// Why the last pass took none although some are left (`budget`, `usage`, `no_agent`,
    /// `new_issues`, `store`); empty when it ran or nothing is left.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub held: String,
    /// Unix seconds of the pass.
    pub at: i64,
    /// Unix seconds since when it runs without a hold, and `done` then: the pace for the time
    /// left in the app.
    #[serde(skip_serializing_if = "is_zero")]
    pub since: i64,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub from: u32,
}

const fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

/// The issues of one repository that wait for triage, as of the pass at `at`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    /// Unix seconds of the pass.
    pub at: i64,
    /// Issue numbers, oldest first: the order triage takes them.
    pub issues: Vec<u64>,
    /// Unix seconds since the first of them is first in line (#1471): a line whose head does
    /// not move for long is stuck, and the status page says so.
    #[serde(default)]
    pub since: i64,
    /// Why the pass stopped before them ([`super::pass::Held::code`]: `usage`, `budget`, …);
    /// empty when it did not.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub held: String,
}

fn pace_unused(pace: &Pace) -> bool {
    *pace == Pace::default()
}

/// How long a pass's list of waiting issues stands: a repository whose triage stopped (switched
/// off, paused) no longer shows issues waiting for it after that.
pub const PENDING_FRESH_SECS: i64 = 15 * 60;

/// Notes what still waits for triage in `repo` after a pass at `now`: the count for the status
/// page and the line in its order for the queue (gone when nothing waits).
pub fn note_waiting(store: &mut Store, repo: String, issues: Vec<u64>, now: i64) {
    store.pulse.waiting.insert(
        repo.clone(),
        u32::try_from(issues.len()).unwrap_or(u32::MAX),
    );
    if issues.is_empty() {
        store.pending.remove(&repo);
    } else {
        let since = store
            .pending
            .get(&repo)
            .filter(|before| before.issues.first() == issues.first() && before.since > 0)
            .map_or(now, |before| before.since);
        store.pending.insert(
            repo,
            Pending {
                at: now,
                issues,
                since,
                held: String::new(),
            },
        );
    }
}

/// `key` (`account/owner/repo`) -> issue number -> its place in triage's line, from the lists
/// still fresh at `now`.
#[must_use]
pub fn pending_places(store: &Store, now: i64) -> BTreeMap<(String, u64), u32> {
    let mut places = BTreeMap::new();
    for (repo, pending) in &store.pending {
        if now - pending.at > PENDING_FRESH_SECS {
            continue;
        }
        for (place, number) in pending.issues.iter().enumerate() {
            places.insert(
                (repo.clone(), *number),
                u32::try_from(place).unwrap_or(u32::MAX),
            );
        }
    }
    places
}

impl Store {
    /// Today's calls of `repo` (key `account/owner/repo`) and its `account`; none on another day.
    #[must_use]
    pub fn spent(&self, day: &str, account: &str, repo: &str) -> (u32, u32) {
        if self.spend.day != day {
            return (0, 0);
        }
        (
            self.spend.repos.get(repo).copied().unwrap_or(0),
            self.spend.accounts.get(account).copied().unwrap_or(0),
        )
    }

    /// Whether `issue` (key `account/owner/repo#n`) had its calls for `day` ([`Take::Repeat`]):
    /// it comes again the next day, so it does not wait in line today and holds no line up.
    #[must_use]
    pub fn repeated(&self, day: &str, issue: &str) -> bool {
        self.spend.day == day
            && self.spend.issues.get(issue).copied().unwrap_or(0) >= super::ISSUE_CALLS_PER_DAY
    }

    /// Reads the file; a missing or broken file is an empty store (every open issue is then
    /// read as the baseline again, nothing is triaged twice by mistake).
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        let mut store: Self = std::fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        store.migrate();
        store
    }

    /// Brings a store of an older [`SCHEMA`] up to date: from before 1, every repository triage
    /// runs on gets the one-time backfill ([`Self::backfill`]).
    pub fn migrate(&mut self) {
        if self.schema < 1 {
            self.backfill.extend(self.since.keys().cloned());
        }
        self.schema = self.schema.max(SCHEMA);
    }

    /// Writes the file atomically.
    ///
    /// # Errors
    /// The folder is not writable.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = dir.join(format!("{FILE}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, dir.join(FILE))
    }

    /// Takes one call for `issue` (key `account/owner/repo#n`) at `now` (seconds) from today's
    /// calls of its repository and `account`, within `caps`, the repeat guard and the runaway
    /// guard; nothing is taken when one holds. A new day and a new hour start from zero.
    pub fn take_call(
        &mut self,
        (day, now): (&str, i64),
        account: &str,
        issue: &str,
        caps: Caps,
    ) -> Take {
        let repo = issue.rsplit_once('#').map_or(issue, |(repo, _)| repo);
        if self.spend.day != day {
            self.spend = Spend {
                day: day.to_owned(),
                ..Spend::default()
            };
        }
        let hour = now.div_euclid(3_600);
        if self.pace.hour != hour {
            let tripped =
                self.pace.calls >= super::RUNAWAY_CALLS_PER_HOUR && hour - self.pace.hour == 1;
            self.pace = Pace {
                hour,
                calls: 0,
                since: if tripped { self.pace.since } else { 0 },
            };
        }
        if self.pace.calls >= super::RUNAWAY_CALLS_PER_HOUR {
            let first = self.pace.calls == super::RUNAWAY_CALLS_PER_HOUR;
            if first {
                // Noted once: the count past the bound marks the hour as logged.
                self.pace.calls += 1;
                if self.pace.since == 0 {
                    self.pace.since = now;
                }
            }
            return Take::Runaway { first };
        }
        let of_issue = self.spend.issues.get(issue).copied().unwrap_or(0);
        if of_issue >= super::ISSUE_CALLS_PER_DAY {
            let first = of_issue == super::ISSUE_CALLS_PER_DAY;
            if first {
                self.spend.issues.insert(issue.to_owned(), of_issue + 1);
            }
            return Take::Repeat { first };
        }
        let in_repo = self.spend.repos.get(repo).copied().unwrap_or(0);
        let in_account = self.spend.accounts.get(account).copied().unwrap_or(0);
        if caps.repo.is_some_and(|cap| in_repo >= cap)
            || caps.account.is_some_and(|cap| in_account >= cap)
        {
            return Take::Budget;
        }
        self.spend.repos.insert(repo.to_owned(), in_repo + 1);
        self.spend
            .accounts
            .insert(account.to_owned(), in_account + 1);
        self.spend.issues.insert(issue.to_owned(), of_issue + 1);
        self.pace.calls += 1;
        Take::Call
    }

    /// Drops the records of `repo` (prefix `account/owner/repo#`) whose issue is not in `open`:
    /// closed or gone. A reopened issue is then new to triage.
    pub fn retain_open(&mut self, repo: &str, open: &std::collections::BTreeSet<u64>) {
        let prefix = format!("{repo}#");
        self.issues.retain(|key, _| {
            key.strip_prefix(&prefix)
                .and_then(|n| n.parse::<u64>().ok())
                .is_none_or(|n| open.contains(&n))
        });
    }
}

/// `YYYY-MM-DD` of `now` (UTC), the budget's day.
#[must_use]
pub fn day_of(now: time::OffsetDateTime) -> String {
    let date = now.to_offset(time::UtcOffset::UTC).date();
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: (&str, i64) = ("2026-11-19", 1_000 * 3_600);
    const CAPS: Caps = Caps {
        repo: Some(2),
        account: Some(3),
    };
    const NONE: Caps = Caps {
        repo: None,
        account: None,
    };

    #[test]
    fn a_chosen_cap_holds_a_repo_and_an_account_per_day() {
        let mut store = Store::default();
        assert_eq!(store.take_call(DAY, "a", "a/o/r#1", CAPS), Take::Call);
        assert_eq!(store.take_call(DAY, "a", "a/o/r#2", CAPS), Take::Call);
        assert_eq!(
            store.take_call(DAY, "a", "a/o/r#3", CAPS),
            Take::Budget,
            "repo used up"
        );
        assert_eq!(store.take_call(DAY, "a", "a/o/s#1", CAPS), Take::Call);
        assert_eq!(
            store.take_call(DAY, "a", "a/o/t#1", CAPS),
            Take::Budget,
            "account used up"
        );
        assert_eq!(
            store.take_call(DAY, "b", "b/o/t#1", CAPS),
            Take::Call,
            "another account"
        );
        assert_eq!(
            store.take_call(("2026-11-20", DAY.1 + 86_400), "a", "a/o/r#1", CAPS),
            Take::Call,
            "a new day starts from zero"
        );
        assert_eq!(store.spend.repos.len(), 1);
        // Without a cap the day never runs out.
        for n in 0..300 {
            let issue = format!("a/o/r#{n}");
            let at = ("2026-11-20", DAY.1 + 86_400);
            assert_eq!(store.take_call(at, "a", &issue, NONE), Take::Call);
        }
    }

    /// The repeat guard: an issue takes at most so many calls a day, noted once; the others go
    /// on, and the next day it may again.
    #[test]
    fn one_issue_cannot_loop() {
        let mut store = Store::default();
        for _ in 0..super::super::ISSUE_CALLS_PER_DAY {
            assert_eq!(store.take_call(DAY, "a", "a/o/r#1", NONE), Take::Call);
        }
        assert_eq!(
            store.take_call(DAY, "a", "a/o/r#1", NONE),
            Take::Repeat { first: true }
        );
        assert_eq!(
            store.take_call(DAY, "a", "a/o/r#1", NONE),
            Take::Repeat { first: false }
        );
        assert_eq!(store.take_call(DAY, "a", "a/o/r#2", NONE), Take::Call);
        let next = ("2026-11-20", DAY.1 + 86_400);
        assert_eq!(store.take_call(next, "a", "a/o/r#1", NONE), Take::Call);
    }

    /// The runaway guard: past the bound within an hour triage pauses until the next hour,
    /// noted once; it counts as lasting only while every hour in a row reaches it.
    #[test]
    fn a_runaway_pauses_until_the_next_hour() {
        let bound = super::super::RUNAWAY_CALLS_PER_HOUR;
        let mut store = Store::default();
        let burst = |store: &mut Store, at: i64| {
            for n in 0..bound {
                let issue = format!("a/o/r#{at}-{n}");
                assert_eq!(store.take_call((DAY.0, at), "a", &issue, NONE), Take::Call);
            }
        };
        let start = DAY.1;
        burst(&mut store, start);
        assert_eq!(store.pace.runaway_since(start), None, "not yet over");
        assert_eq!(
            store.take_call((DAY.0, start + 60), "a", "a/o/x#1", NONE),
            Take::Runaway { first: true }
        );
        assert_eq!(
            store.take_call((DAY.0, start + 120), "a", "a/o/x#1", NONE),
            Take::Runaway { first: false }
        );
        assert_eq!(store.pace.runaway_since(start + 120), Some(start + 60));
        // The next hour starts anew and reaches it again: the runaway lasts.
        let next = start + 3_600;
        burst(&mut store, next);
        assert_eq!(
            store.take_call((DAY.0, next + 10), "a", "a/o/x#2", NONE),
            Take::Runaway { first: true }
        );
        assert_eq!(store.pace.runaway_since(next + 10), Some(start + 60));
        // An hour below the bound ends it.
        let calm = next + 3_600;
        assert_eq!(
            store.take_call((DAY.0, calm), "a", "a/o/y#1", NONE),
            Take::Call
        );
        assert_eq!(
            store.pace.runaway_since(calm),
            Some(start + 60),
            "the last hour ran away"
        );
        assert_eq!(store.pace.runaway_since(calm + 3_600), None);
        let later = (DAY.0, calm + 3_600);
        assert_eq!(store.take_call(later, "a", "a/o/y#2", NONE), Take::Call);
        assert_eq!(store.pace.since, 0);
    }

    /// #1471: the line's head keeps its start while it stays first; a new head starts anew.
    #[test]
    fn the_head_of_the_line_keeps_its_start() {
        let mut store = Store::default();
        note_waiting(&mut store, "a/o/r".into(), vec![3, 4], 100);
        note_waiting(&mut store, "a/o/r".into(), vec![3, 4, 5], 200);
        assert_eq!(store.pending["a/o/r"].since, 100);
        note_waiting(&mut store, "a/o/r".into(), vec![4, 5], 300);
        assert_eq!(store.pending["a/o/r"].since, 300);
        note_waiting(&mut store, "a/o/r".into(), Vec::new(), 400);
        note_waiting(&mut store, "a/o/r".into(), vec![4], 500);
        assert_eq!(store.pending["a/o/r"].since, 500);
    }

    #[test]
    fn waiting_issues_keep_their_order_and_age_out() {
        let mut store = Store::default();
        store.pending.insert(
            "a/o/r".into(),
            Pending {
                at: 1_000,
                issues: vec![7, 3],
                ..Pending::default()
            },
        );
        store.pending.insert(
            "a/o/old".into(),
            Pending {
                at: 1_000 - PENDING_FRESH_SECS - 1,
                issues: vec![1],
                ..Pending::default()
            },
        );
        let places = pending_places(&store, 1_000);
        assert_eq!(places.get(&("a/o/r".into(), 7)), Some(&0));
        assert_eq!(places.get(&("a/o/r".into(), 3)), Some(&1));
        assert_eq!(
            places.get(&("a/o/old".into(), 1)),
            None,
            "a stopped triage shows nothing"
        );
        let text = serde_json::to_string(&store).unwrap();
        let back: Store = serde_json::from_str(&text).unwrap();
        assert_eq!(back, store);
        let none: Store = serde_json::from_str("{}").unwrap();
        assert!(none.pending.is_empty(), "older files read without the list");
    }

    #[test]
    fn closed_issues_are_forgotten_so_a_reopen_is_new() {
        let mut store = Store::default();
        let record = Record {
            fingerprint: Fingerprint::of("t", "b"),
            outcome: Outcome::Triaged,
            at: 0,
            labels: Vec::new(),
            question: None,
            duplicate_of: None,
            backlog: false,
        };
        for key in ["a/o/r#1", "a/o/r#2", "a/o/r2#2"] {
            store.issues.insert(key.into(), record.clone());
        }
        store.retain_open("a/o/r", &[1].into_iter().collect());
        let keys: Vec<&str> = store.issues.keys().map(String::as_str).collect();
        assert_eq!(keys, ["a/o/r#1", "a/o/r2#2"]);
    }

    #[test]
    fn round_trip_and_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::default();
        store.since.insert("a/o/r".into(), 5);
        store.save(dir.path()).unwrap();
        assert_eq!(Store::load(dir.path()), store);
        std::fs::write(dir.path().join(FILE), "{broken").unwrap();
        assert_eq!(Store::load(dir.path()), Store::default());
    }

    #[test]
    fn a_file_of_before_the_backfill_marks_every_repository_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), r#"{"since":{"a/o/r":5,"a/o/s":6}}"#).unwrap();
        let mut store = Store::load(dir.path());
        assert_eq!(store.schema, SCHEMA);
        assert_eq!(
            store.backfill.iter().collect::<Vec<_>>(),
            ["a/o/r", "a/o/s"]
        );
        store.backfill.clear();
        store.save(dir.path()).unwrap();
        assert!(Store::load(dir.path()).backfill.is_empty(), "only once");
    }

    #[test]
    fn day_is_utc() {
        let now = time::macros::datetime!(2026-11-19 23:30 -02:00);
        assert_eq!(day_of(now), "2026-11-20");
    }
}
