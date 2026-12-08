//! What the cleanup remembers (`autoclean.json` in the state folder) and what the user set
//! (`autoclean-settings.json`): last run per item, totals, the last run, the
//! breakdown of "other programs" and the suggestions.

use super::breakdown::Breakdown;
use super::suggest::Suggestion;
use super::{Item, Mode, Outcome, Reason, Report};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FILE: &str = "autoclean.json";
const SETTINGS: &str = "autoclean-settings.json";

/// The last run, for the Storage page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRun {
    pub at: i64,
    pub reason: Reason,
    pub freed: u64,
    /// Bytes per item that freed something, largest first.
    pub items: Vec<(Item, u64)>,
}

/// Why a candidate stayed, in the words the Storage page uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    /// Used or built recently: it goes once it rested long enough.
    Recent,
    /// A program uses it right now (open files, a build, its tool runs).
    InUse,
    /// Not provably regenerable here (tracked, not ignored, elsewhere, a link …): it stays.
    Protected,
    /// Its state could not be read; the next pass tries again.
    Unknown,
}

impl Kept {
    /// The class of a skip reason of one candidate.
    #[must_use]
    pub fn of(reason: &str) -> Self {
        let r = reason;
        if matches!(
            r,
            "built-recently" | "used-recently" | "updated-recently" | "too-recent"
        ) {
            Self::Recent
        } else if r == "open-files"
            || r == "build-lock-held"
            || r.starts_with("build-running")
            || r.starts_with("owner-running")
            || r.starts_with("named-by")
            || r.starts_with("in-use")
        {
            Self::InUse
        } else if r.ends_with("-unknown") || r == "cancelled" || r.starts_with("timeout") {
            Self::Unknown
        } else {
            Self::Protected
        }
    }
}

/// One item's account: what it freed so far and, from its last real run, how many candidates
/// stayed and why.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemAccount {
    pub freed: u64,
    pub kept: BTreeMap<Kept, u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Unix seconds each item last ran.
    pub last: BTreeMap<Item, i64>,
    /// Bytes freed since the first run.
    pub total_freed: u64,
    /// The last run that freed something or was asked for.
    pub last_run: Option<LastRun>,
    /// Unix seconds the running cleanup started; `None`: none runs.
    pub running_since: Option<i64>,
    /// Unix seconds of the last scheduled check.
    pub last_check: i64,
    pub breakdown: Option<Breakdown>,
    pub suggestions: Vec<Suggestion>,
    /// Per item: freed so far, what stayed at its last run.
    pub accounts: BTreeMap<Item, ItemAccount>,
    /// Finished worktrees removed by themselves (opt-in).
    pub auto_worktrees: AutoWorktrees,
    /// Build output in the user's own repositories the confirmed removal would take now
    /// (#1418), largest first, as of the last survey.
    pub repo_build: Vec<RepoBuild>,
    /// What went within the last day, per removal and part ([`Self::note`]): the Storage page
    /// says what the automatic cleanup freed in the last 24 hours and what went after the
    /// person's confirmation, never a total since the first run (that read as a contradiction
    /// next to the free space).
    pub recent: Vec<Freed>,
    /// The last removal of the build output of the user's repositories the user asked for on
    /// the Storage page: it runs, or what it freed.
    pub repo_job: Option<RepoJob>,
}

/// A removal of the build output of the user's repositories the user asked for ([`State::repo_job`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoJob {
    /// Unix seconds it started.
    pub started_at: i64,
    /// Unix seconds it ended; 0 while it runs.
    pub finished_at: i64,
    /// Bytes freed so far, then in all.
    pub freed: u64,
}

/// Seconds after which a removal that never said it ended counts as ended (the service
/// stopped while it ran): longer than the time limits of its items together.
pub const REPO_JOB_STALE_SECS: i64 = 2 * 3600;

/// Seconds the Storage page says what the last removal the user asked for freed.
pub const REPO_JOB_SHOWN_SECS: i64 = 3600;

impl RepoJob {
    /// Whether it runs at `now`.
    #[must_use]
    pub const fn running(&self, now: i64) -> bool {
        self.finished_at == 0 && self.started_at > 0 && now - self.started_at < REPO_JOB_STALE_SECS
    }
}

/// Where the removal of the build output of the user's repositories the user asked for stands,
/// for the Storage page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum RepoJobView {
    /// Nothing asked for lately.
    #[default]
    Idle,
    /// Asked for at `at` (Unix seconds); the service starts it within seconds.
    Queued { at: i64 },
    /// Runs since `since`; `freed` so far.
    Running { since: i64, freed: u64 },
    /// Ended at `at` and freed `freed`.
    Done { at: i64, freed: u64 },
}

impl RepoJobView {
    /// The view at `now` of the last removal and of a request that waits (`asked`: when).
    #[must_use]
    pub fn of(job: Option<RepoJob>, asked: Option<i64>, now: i64) -> Self {
        if let Some(j) = job
            && j.running(now)
        {
            return Self::Running {
                since: j.started_at,
                freed: j.freed,
            };
        }
        if let Some(at) = asked {
            return Self::Queued { at };
        }
        match job {
            Some(j) if j.finished_at > 0 && now - j.finished_at < REPO_JOB_SHOWN_SECS => {
                Self::Done {
                    at: j.finished_at,
                    freed: j.freed,
                }
            }
            _ => Self::Idle,
        }
    }
}

/// One removal within the last day ([`State::recent`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Freed {
    /// Unix seconds it ended.
    pub at: i64,
    pub bytes: u64,
    /// `breakdown::Part::key` of "other programs", or [`OWN_BUILD`] for Gitoodo's own build
    /// output.
    pub part: String,
    /// It went after the person confirmed it (#1418), not by itself.
    pub confirmed: bool,
}

/// [`Freed::part`] of the build output in Gitoodo's own worktrees, removed by itself.
pub const OWN_BUILD: &str = "own_build";

/// One folder of build output in the user's own repositories that "Remove build output of your
/// repositories" takes (#1418).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoBuild {
    pub path: PathBuf,
    /// The item's code (`B1` …).
    pub item: String,
    pub bytes: u64,
}

impl State {
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read(state_dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes the state atomically (a crash leaves the old or the new file, never half).
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let tmp = state_dir.join(format!("{FILE}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, state_dir.join(FILE))
    }

    /// Takes a real run in: when each item ran, what it freed.
    pub fn record(&mut self, report: &Report) {
        if report.mode != Mode::Real {
            return;
        }
        for item in report.ran_items() {
            self.last.insert(item, report.started_at);
        }
        // An item skipped as a whole for a lasting reason ran its check: not again before its
        // interval. Unknown answers and running owners try again at the next check.
        for e in &report.entries {
            if let Outcome::Skipped { reason } = &e.outcome
                && e.target.is_empty()
                && matches!(
                    reason.as_str(),
                    "nothing-to-do" | "tool-not-installed" | "not-on-this-system"
                )
            {
                self.last.insert(e.item, report.started_at);
            }
        }
        self.account(report);
        let confirmed = report.reason == Reason::Confirmed;
        let mut per_part: BTreeMap<&'static str, u64> = BTreeMap::new();
        for (item, bytes) in report.per_item() {
            *per_part.entry(item.part()).or_insert(0) += bytes;
        }
        for (part, bytes) in per_part {
            self.note(report.finished_at, bytes, part, confirmed);
        }
        self.total_freed = self.total_freed.saturating_add(report.freed);
        if report.freed > 0 || report.reason.eager() {
            let mut items: Vec<(Item, u64)> = report
                .per_item()
                .into_iter()
                .filter(|(_, b)| *b > 0)
                .collect();
            items.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
            self.last_run = Some(LastRun {
                at: report.finished_at,
                reason: report.reason,
                freed: report.freed,
                items,
            });
        }
    }
}

impl State {
    /// Takes one removal into [`Self::recent`] and forgets what is older than a day.
    pub fn note(&mut self, at: i64, bytes: u64, part: &str, confirmed: bool) {
        if bytes > 0 {
            self.recent.push(Freed {
                at,
                bytes,
                part: part.to_owned(),
                confirmed,
            });
        }
        let newest = self.recent.iter().map(|f| f.at).max().unwrap_or(at).max(at);
        self.recent.retain(|f| f.at > newest - super::DAY);
    }

    /// What went within the day before `now`, by itself and after a confirmation, in `part`
    /// (`None`: all parts).
    #[must_use]
    pub fn day(&self, now: i64, part: Option<&str>) -> Day {
        let mut day = Day::default();
        for f in &self.recent {
            if f.at <= now - super::DAY || part.is_some_and(|p| p != f.part) {
                continue;
            }
            if f.confirmed {
                day.confirmed = day.confirmed.saturating_add(f.bytes);
            } else {
                day.auto = day.auto.saturating_add(f.bytes);
                day.auto_at = day.auto_at.max(f.at);
            }
        }
        day
    }

    /// Per item of the run: its freed bytes add up; what stayed replaces the last run's count.
    fn account(&mut self, report: &Report) {
        let mut kept: BTreeMap<Item, BTreeMap<Kept, u32>> = BTreeMap::new();
        for e in &report.entries {
            if let Outcome::Skipped { reason } = &e.outcome
                && !e.target.is_empty()
            {
                *kept
                    .entry(e.item)
                    .or_default()
                    .entry(Kept::of(reason))
                    .or_insert(0) += 1;
            }
        }
        for item in report.ran_items() {
            self.accounts.entry(item).or_default().kept = kept.remove(&item).unwrap_or_default();
        }
        for (item, bytes) in report.per_item() {
            if bytes > 0 {
                let a = self.accounts.entry(item).or_default();
                a.freed = a.freed.saturating_add(bytes);
            }
        }
    }

    /// The accounts summed per part of "other programs" ([`Item::part`]), with what went there
    /// within the day before `now`.
    #[must_use]
    pub fn parts(&self, now: i64) -> Vec<PartAccount> {
        let mut out: Vec<PartAccount> = Vec::new();
        for (item, a) in &self.accounts {
            let key = item.part();
            let i = if let Some(i) = out.iter().position(|p| p.key == key) {
                i
            } else {
                let day = self.day(now, Some(key));
                out.push(PartAccount {
                    key: key.to_owned(),
                    freed: 0,
                    kept: BTreeMap::new(),
                    auto_day: day.auto,
                    confirmed_day: day.confirmed,
                });
                out.len() - 1
            };
            let p = &mut out[i];
            p.freed = p.freed.saturating_add(a.freed);
            // The build output of the person's repositories goes only after their confirmation
            // (#1418): what stayed at a pass is no "stays for now" of an automatic cleanup.
            if item.users_repo() {
                continue;
            }
            for (k, n) in &a.kept {
                *p.kept.entry(*k).or_insert(0) += n;
            }
        }
        out
    }
}

/// What the cleanup did in one part of "other programs": freed so far, what went within the
/// last day (by itself, after a confirmation), and how many candidates stayed at the last
/// automatic run and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartAccount {
    /// `breakdown::Part::key`.
    pub key: String,
    /// Since the first run, also from versions before #1418 that removed the build output of
    /// the person's repositories by themselves; the page does not show it.
    pub freed: u64,
    pub kept: BTreeMap<Kept, u32>,
    /// Freed by itself within the last 24 hours.
    pub auto_day: u64,
    /// Freed after the person's confirmation within the last 24 hours.
    pub confirmed_day: u64,
}

/// What went within one day ([`State::day`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Day {
    /// Freed by itself (the automatic cleanup and Gitoodo's own build output).
    pub auto: u64,
    /// Unix seconds of the last removal by itself in the day (0: none).
    pub auto_at: i64,
    /// Freed after the person's confirmation.
    pub confirmed: u64,
}

/// The cleanup as the Storage page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Overview {
    /// Unix seconds the running pass started; `None`: none runs.
    pub running_since: Option<i64>,
    pub total_freed: u64,
    pub last_run: Option<LastRun>,
    pub breakdown: Option<Breakdown>,
    pub suggestions: Vec<Suggestion>,
    /// Per part of "other programs": what the cleanup freed and what stayed, and why.
    pub parts: Vec<PartAccount>,
    pub auto_worktrees: AutoWorktrees,
    /// What "Remove build output of your repositories" takes, largest first.
    pub repo_build: Vec<RepoBuild>,
    /// Where that removal stands when the user asked for it.
    pub repo_job: RepoJobView,
    /// What went within the last 24 hours.
    pub day: Day,
}

/// The overview from `autoclean.json`; `None` before the first pass or survey.
#[must_use]
pub fn overview(state_dir: &Path) -> Option<Overview> {
    if !state_dir.join(FILE).exists() {
        return None;
    }
    let s = State::load(state_dir);
    let now = crate::hygiene::now_secs();
    let asked = super::service::asked_at(state_dir, super::service::REPO_BUILD);
    Some(Overview {
        repo_job: RepoJobView::of(s.repo_job, asked, now),
        day: s.day(now, None),
        parts: s.parts(now),
        auto_worktrees: s.auto_worktrees,
        running_since: s.running_since,
        total_freed: s.total_freed,
        last_run: s.last_run,
        breakdown: s.breakdown,
        suggestions: s.suggestions,
        repo_build: s.repo_build,
    })
}

/// Changes the state under the file (load, change, save).
///
/// # Errors
/// The file cannot be written.
pub fn update(state_dir: &Path, change: impl FnOnce(&mut State)) -> std::io::Result<()> {
    let mut state = State::load(state_dir);
    change(&mut state);
    state.save(state_dir)
}

/// What the user set: folders never to touch (G7) and items switched off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `true` switches the automatic cleanup off as a whole.
    pub disabled: bool,
    pub exclude: Vec<PathBuf>,
    pub off: Vec<Item>,
    /// Finished worktrees (merged, clean, pushed, resting) go by themselves (opt-in).
    pub remove_safe_worktrees: bool,
    /// When space is short (the disk runs low, or a build that waits does not fit), the build
    /// output of the user's own repositories goes by itself as well, after Gitoodo's own and the
    /// caches ([`super::Reason::ReposShort`], #1804); on by default. Stored as
    /// `repo_build_auto`: the earlier opt-in `repo_build_when_short` (off unless switched on)
    /// is no longer read, so every installation starts with it on.
    #[serde(rename = "repo_build_auto")]
    pub repo_build_when_short: bool,
    /// Hours an own session's worktree, or another worktree an agent added below the worktree
    /// root, must be idle before its build output goes (`crate::hygiene::idle_build`); absent:
    /// [`crate::hygiene::idle_build::DEFAULT_IDLE_HOURS`], `0`: never.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_build_idle_hours: Option<u64>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            disabled: false,
            exclude: Vec::new(),
            off: Vec::new(),
            remove_safe_worktrees: false,
            repo_build_when_short: true,
            session_build_idle_hours: None,
        }
    }
}

impl Settings {
    #[must_use]
    pub fn load(config_dir: &Path) -> Self {
        std::fs::read(config_dir.join(SETTINGS))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes the settings (a temp file renamed into place).
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, config_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(config_dir)?;
        let text = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let tmp = config_dir.join(format!("{SETTINGS}.tmp"));
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, config_dir.join(SETTINGS))
    }
}

/// What the opt-in removal of finished worktrees did so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoWorktrees {
    pub count: u32,
    pub freed: u64,
    /// Unix seconds of the last removal; 0: none yet.
    pub at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autoclean::{DAY, Entry};

    #[test]
    fn a_real_run_is_recorded_a_plan_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut report = Report {
            reason: Reason::Scheduled,
            mode: Mode::Plan,
            started_at: 100,
            finished_at: 110,
            entries: vec![
                Entry {
                    item: Item::NpmCache,
                    target: "/c".into(),
                    outcome: Outcome::Freed { bytes: 7 },
                },
                Entry {
                    item: Item::UvCache,
                    target: String::new(),
                    outcome: Outcome::Skipped {
                        reason: "tool-not-installed".into(),
                    },
                },
                Entry {
                    item: Item::PnpmStore,
                    target: String::new(),
                    outcome: Outcome::Skipped {
                        reason: "process-table-unknown".into(),
                    },
                },
            ],
            freed: 7,
            would_free: 0,
            cancelled: false,
            target_reached: false,
        };
        let mut state = State::default();
        state.record(&report);
        assert_eq!(state, State::default());
        report.mode = Mode::Real;
        state.record(&report);
        assert_eq!(state.last.get(&Item::NpmCache), Some(&100));
        assert_eq!(state.last.get(&Item::UvCache), Some(&100));
        assert_eq!(
            state.last.get(&Item::PnpmStore),
            None,
            "unknown tries again"
        );
        assert_eq!(state.total_freed, 7);
        state.save(dir.path()).unwrap();
        assert_eq!(State::load(dir.path()), state);
        assert_eq!(Settings::load(dir.path()), Settings::default());
    }

    #[test]
    fn the_page_learns_what_went_in_the_last_day_never_a_total_since_the_first_run() {
        let mut state = State {
            total_freed: 307,
            ..State::default()
        };
        let now = 10 * DAY;
        state.note(now - DAY - 1, 100, "caches", false);
        state.note(now - 3_600, 7, "caches", false);
        state.note(now - 60, 5, OWN_BUILD, false);
        state.note(now - 30, 40, "build", true);
        state.note(now - 10, 0, "temp", false);
        assert_eq!(state.recent.len(), 4, "an empty removal is not kept");
        state.note(now + DAY, 0, "temp", false);
        assert!(state.recent.is_empty(), "older than a day is forgotten");
        for (at, bytes, part, confirmed) in [
            (now - DAY - 1, 100, "caches", false),
            (now - 3_600, 7, "caches", false),
            (now - 60, 5, OWN_BUILD, false),
            (now - 30, 40, "build", true),
        ] {
            state.note(at, bytes, part, confirmed);
        }
        let day = state.day(now, None);
        assert_eq!(
            day,
            Day {
                auto: 12,
                auto_at: now - 60,
                confirmed: 40
            }
        );
        assert_eq!(state.day(now, Some("build")).auto, 0);
        assert_eq!(state.day(now + DAY, None), Day::default());
    }

    /// The page learns where a removal the user asked for stands: waiting, running with what
    /// went so far, then what it freed; a run whose service stopped does not run forever.
    #[test]
    fn a_requested_removal_is_queued_then_runs_then_is_done() {
        let now = 10 * DAY;
        assert_eq!(RepoJobView::of(None, None, now), RepoJobView::Idle);
        assert_eq!(
            RepoJobView::of(None, Some(now - 5), now),
            RepoJobView::Queued { at: now - 5 }
        );
        let running = RepoJob {
            started_at: now - 30,
            finished_at: 0,
            freed: 7,
        };
        // Running wins over a request that waits.
        assert_eq!(
            RepoJobView::of(Some(running), Some(now - 5), now),
            RepoJobView::Running {
                since: now - 30,
                freed: 7
            }
        );
        let done = RepoJob {
            finished_at: now - 10,
            freed: 9,
            ..running
        };
        assert_eq!(
            RepoJobView::of(Some(done), None, now),
            RepoJobView::Done {
                at: now - 10,
                freed: 9
            }
        );
        // A new request after it ended waits again; long after, the page is quiet.
        assert_eq!(
            RepoJobView::of(Some(done), Some(now), now),
            RepoJobView::Queued { at: now }
        );
        assert_eq!(
            RepoJobView::of(Some(done), None, now + REPO_JOB_SHOWN_SECS),
            RepoJobView::Idle
        );
        assert_eq!(
            RepoJobView::of(Some(running), None, now + REPO_JOB_STALE_SECS),
            RepoJobView::Idle,
            "a service that stopped mid-run"
        );
        let text = serde_json::to_string(&RepoJobView::Running { since: 1, freed: 2 }).unwrap();
        assert_eq!(text, r#"{"state":"running","since":1,"freed":2}"#);
    }

    /// The build output of the user's repositories goes by itself when space is short unless the
    /// user switches it off; the earlier opt-in (off unless switched on) is no longer read.
    #[test]
    fn the_repositories_build_output_goes_when_short_unless_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Settings::default().repo_build_when_short);
        assert!(Settings::load(dir.path()).repo_build_when_short);
        std::fs::write(
            dir.path().join(SETTINGS),
            r#"{"exclude":[],"repo_build_when_short":false}"#,
        )
        .unwrap();
        assert!(Settings::load(dir.path()).repo_build_when_short);
        let off = Settings {
            repo_build_when_short: false,
            ..Settings::default()
        };
        off.save(dir.path()).unwrap();
        assert!(!Settings::load(dir.path()).repo_build_when_short);
        let text = std::fs::read_to_string(dir.path().join(SETTINGS)).unwrap();
        assert!(text.contains(r#""repo_build_auto": false"#), "{text}");
    }
}
