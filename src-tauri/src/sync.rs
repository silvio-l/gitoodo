//! Background sync: one loop per account (backoff lives in `gitoodo_core::sync`), snapshot
//! and counts events to the webview, the tray counter and one system notification per new
//! question.

use crate::accounts::Accounts;
use crate::commands::AppState;
use crate::notify_target::NotifyTarget;
use crate::sync_state::{
    EVENT_SYNC_FINISHED, EVENT_SYNC_STARTED, SyncState, SyncStateEvent, SyncStatus, now_ms, overall,
};
use crate::texts::UiTexts;
use crate::tray::show_counts;
use gitoodo_core::answer_lock::{AnsweredBy, ItemLocks};
use gitoodo_core::mobile::push::{PushItem, PushKind, PushNotice};
use gitoodo_core::question::QuestionBlock;
use gitoodo_core::store::{self, AccountConfig, SeenMarks, SeenState, SnoozeMarks, ViewedState};
use gitoodo_core::sync::repo_list::{self, RepoListChange};
use gitoodo_core::sync::{
    AccountSync, ControlHandles, Counts, FetchError, FetchOptions, FetchStep, IssueRead, ListPlace,
    LocalAnswers, LoopConfig, QuestionEntry, ReadPass, RepoCounts, SnoozedQuestion, SyncCause,
    Toast, ToastItem, account_counts, fetch_account, fetch_issue, is_approval, is_locally_answered,
    item_activity, list_place, only_snoozed, prune_answers, question_key, run_account_loop,
    unseen_keys, within_autopilot, within_scope, without_disabled, without_snoozed,
    without_ungated,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter as _, Manager as _, Runtime, State};
use time::OffsetDateTime;

/// The dashboard costs one request per repo and label, so it is refreshed at most this often.
const DASHBOARD_EVERY: Duration = Duration::from_secs(5 * 60);

/// How long a question the dispatcher announced keeps the poll from announcing it again (#939).
const ANNOUNCED_FOR: Duration = Duration::from_secs(30 * 60);

/// Last dashboard rows of an account and when they were fetched.
struct DashboardRows {
    rows: Vec<RepoCounts>,
    at: Instant,
    /// Set when the Leitstand settings changed: the next poll rebuilds the rows at once (#196).
    outdated: bool,
}

/// Whether the next poll fetches the dashboard: never fetched, outdated or older than the period.
fn dashboard_due(rows: Option<(Duration, bool)>) -> bool {
    rows.is_none_or(|(age, outdated)| outdated || age >= DASHBOARD_EVERY)
}

/// Whether this poll reads the dashboard, and whether the next poll follows at once.
///
/// An account's first poll in this process leaves the dashboard out (`first`): its questions
/// and repo list are there after a few seconds, while counting every repo's labels took
/// 46–119 s on a real forge with 36 repos (`docs/startup.md`, "Start cost"). The next poll
/// follows at once and reads the rows; until then the window keeps the rows it shows.
fn dashboard_plan(rows: Option<(Duration, bool)>, first: bool) -> (bool, bool) {
    if first && rows.is_none() {
        return (false, true);
    }
    (dashboard_due(rows), false)
}

/// Emitted to the webview after every poll of an account.
pub const EVENT_SNAPSHOT: &str = "snapshot";
/// Payload: [`Counts`] over all accounts; the same value the tray shows.
pub const EVENT_COUNTS: &str = "counts";
/// Payload: [`Unseen`]; sent with every [`EVENT_COUNTS`], tells the lists which items are new.
pub const EVENT_UNSEEN: &str = "unseen";

/// Emitted while a poll runs (#940): the account's repos once listed, then each repo once it is
/// through, so the window shows every repo as it arrives instead of waiting for the account.
pub const EVENT_REPO_PROGRESS: &str = "repo-progress";

/// Payload of [`EVENT_REPO_PROGRESS`]: either `listed`, `reading` (with its `pass`) or `repo`
/// (with its dashboard row when this poll reads the dashboard and the repo has one, and whether
/// it failed this round). Names and counts only: never a URL with credentials or a token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoProgress {
    pub account: String,
    pub listed: Option<Vec<String>>,
    /// The repo a pass starts reading; the window names it and notices when it takes long.
    pub reading: Option<String>,
    /// `"questions"` or `"issues"` with `reading`.
    pub pass: Option<&'static str>,
    pub repo: Option<String>,
    pub row: Option<RepoCounts>,
    /// With `repo`: it could not be read this round; the poll went on with the others.
    pub failed: bool,
}

impl RepoProgress {
    fn of(account: &str, step: FetchStep) -> Self {
        let blank = Self {
            account: account.to_owned(),
            listed: None,
            reading: None,
            pass: None,
            repo: None,
            row: None,
            failed: false,
        };
        match step {
            FetchStep::Listed(names) => Self {
                listed: Some(names),
                ..blank
            },
            FetchStep::Reading { name, pass } => Self {
                reading: Some(name),
                pass: Some(match pass {
                    ReadPass::Questions => "questions",
                    ReadPass::Issues => "issues",
                }),
                ..blank
            },
            FetchStep::Repo { name, row, failed } => Self {
                repo: Some(name),
                row,
                failed,
                ..blank
            },
        }
    }
}

/// Emitted whenever the repo list of an account changed: a poll, the sync button, the
/// settings or a focused window listed it and found repos added or removed, or listed it for the
/// first time since the start. Payload: [`RepoListEvent`].
pub const EVENT_REPO_LIST: &str = "repo-list";

/// Payload of [`EVENT_REPO_LIST`]: every repo the forge lists for the account (switched off ones
/// too), sorted, and what changed since the previous listing. Names only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoListEvent {
    pub account: String,
    pub repos: Vec<String>,
    #[serde(flatten)]
    pub change: RepoListChange,
}

/// Payload: [`AnswerEvent`]; an answer from any client (window, tray, paired phone) is being
/// sent, was posted or failed (#1873). The windows keep their answer marks with it.
pub const EVENT_ANSWERED: &str = "answered";

/// An item of one account: `(account, repo, number)`.
type ItemId = (String, String, u64);

fn item_id(account: &str, repo: &str, number: u64) -> ItemId {
    (account.to_owned(), repo.to_owned(), number)
}

fn rfc3339(at: OffsetDateTime) -> Option<String> {
    at.format(&time::format_description::well_known::Rfc3339)
        .ok()
}

/// What [`SyncHub::mark_answered`] replaced, for [`SyncHub::restore_answered`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PreviousMark {
    at: Option<OffsetDateTime>,
    by: Option<AnsweredBy>,
}

/// Where an answer stands (#1873).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerState {
    /// Sent to the forge; the question is hidden meanwhile (#941).
    Sending,
    /// The forge took it, or an answer was already there.
    Answered,
    /// The post failed; the question is open again unless an earlier mark is back.
    Failed,
}

/// What a client did with the item (#1876): answered a question, closed the issue, finished a
/// task or handed it back. Each one takes the item out of every list at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerAction {
    #[default]
    Answer,
    Close,
    Done,
    HandBack,
}

/// Payload of [`EVENT_ANSWERED`]: the item, the state, the core's mark after the change (RFC 3339;
/// `None`: open again), where the answer came from and what it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnswerEvent {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub state: AnswerState,
    pub at: Option<String>,
    pub by: AnsweredBy,
    pub action: AnswerAction,
}

/// Unseen item keys (`q:<repo>#<number>`) per account; accounts without any are left out.
pub type Unseen = BTreeMap<String, Vec<String>>;

/// Payload of [`EVENT_SNAPSHOT`]: the last good questions of one account and the current error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SnapshotEvent {
    pub account: String,
    pub questions: Vec<QuestionEntry>,
    /// Last dashboard rows (may be older than `questions` while the account fails).
    pub dashboard: Vec<RepoCounts>,
    /// English text of the current error, for logs and support; the app shows `cause`.
    pub error: Option<String>,
    /// What the app shows of the current error, in the user's language (#1088).
    pub cause: Option<SyncCause>,
    /// Enabled repos of the account from its last repo listing (filter options, #134);
    /// `None` until the first listing.
    pub repos: Option<Vec<String>>,
    /// How many repos of that listing are hidden (Settings → Repos, "Hidden"), so the app can
    /// say why it shows fewer repos than the forge account has; `None` until the first listing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<usize>,
    /// False until the account's first poll finished (the UI shows its skeleton meanwhile).
    pub synced: bool,
    /// The account's dashboard rows were not read yet in this run: `dashboard` is empty for
    /// that reason, not because there are none ([`dashboard_plan`]).
    #[serde(default)]
    pub rows_pending: bool,
    /// Repos with the autopilot on (#897): only what waits there counts and shows in "Fragen an
    /// mich" at first; `None` when every repo counts (direct mode or `asked_all_repos`).
    pub autopilot: Option<Vec<String>>,
    /// Questions hidden by a snooze with their wake-up time, earliest first (#1065): "Fragen an
    /// mich" lists them under "Zurückgestellt" so they stay findable. Left out when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snoozed: Vec<SnoozedQuestion>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Managed state: running loops and what they last reported.
pub struct SyncHub {
    dir: PathBuf,
    seen: Mutex<SeenState>,
    loops: Mutex<HashMap<String, ControlHandles>>,
    states: Mutex<HashMap<String, AccountSync>>,
    entries: Mutex<HashMap<String, Vec<QuestionEntry>>>,
    /// Keys ([`question_key`]) of the entries per account found only by views whose tray counter
    /// is off (#1376): the window lists and counts them, tray, Dock, reminders and notifications
    /// leave them out.
    quiet: Mutex<HashMap<String, HashSet<String>>>,
    dashboard: Mutex<HashMap<String, DashboardRows>>,
    /// Accounts whose first poll ran (without the dashboard, [`dashboard_plan`]).
    polled_once: Mutex<HashSet<String>>,
    /// Every repo name per account from the last successful listing (switched off ones too;
    /// readers drop those), and when it was listed.
    repos: Mutex<HashMap<String, Vec<String>>>,
    listed_at: Mutex<HashMap<String, Instant>>,
    status: Mutex<HashMap<String, SyncStatus>>,
    /// Full names of the switched-off repos per account (#135). The stored lists stay complete;
    /// every read goes through [`without_disabled`], so switching a repo off hides its items at
    /// once and switching it on shows them again.
    disabled: Mutex<HashMap<String, Vec<String>>>,
    /// Questions answered through the app, per account; hidden from the counts until the next
    /// poll confirms them (see `gitoodo_core::sync::counts`).
    answered: Mutex<HashMap<String, LocalAnswers>>,
    /// Where each mark in `answered` came from (#1873): the window, a paired phone or the forge.
    answered_by: Mutex<HashMap<ItemId, AnsweredBy>>,
    /// One answer per item at a time, from any client (#1873, `crate::answer::answer_card`).
    pub(crate) answer_locks: ItemLocks,
    /// Seen marks per account, persisted in `viewed.json` (local only, never exported).
    viewed: Mutex<ViewedState>,
    /// Wake-up time (unix seconds) the snooze timer is armed for, if any.
    wake_armed: Mutex<Option<i64>>,
    /// Every repo counts (#897): direct mode or the setting `asked_all_repos`; otherwise only the
    /// repos with the autopilot on.
    all_repos: Mutex<bool>,
    /// Settings saves waiting to settle into one sync (#755).
    batch: std::sync::Arc<gitoodo_core::sync::batch::SettingsBatch>,
    /// Questions the dispatcher's notification already announced, per account, repo and number,
    /// with the time (#939): the poll that finds them does not announce them a second time.
    announced: Mutex<HashMap<(String, String, u64), Instant>>,
    /// The steps of each account's latest poll so far (#1421): a window that opens while a poll
    /// runs missed their events and replays them ([`get_repo_progress`]). A new listing starts
    /// an account's steps over.
    steps: Mutex<HashMap<String, Vec<RepoProgress>>>,
}

impl SyncHub {
    /// # Errors
    /// Unreadable seen- or viewed-file from a newer app version.
    pub fn load(dir: PathBuf) -> Result<Self, store::StoreError> {
        let seen = store::load_seen(&dir)?;
        let viewed = store::load_viewed(&dir)?;
        Ok(Self {
            dir,
            seen: Mutex::new(seen),
            loops: Mutex::default(),
            states: Mutex::default(),
            entries: Mutex::default(),
            quiet: Mutex::default(),
            dashboard: Mutex::default(),
            polled_once: Mutex::default(),
            repos: Mutex::default(),
            listed_at: Mutex::default(),
            status: Mutex::default(),
            disabled: Mutex::default(),
            answered: Mutex::default(),
            answered_by: Mutex::default(),
            answer_locks: ItemLocks::default(),
            viewed: Mutex::new(viewed),
            wake_armed: Mutex::new(None),
            all_repos: Mutex::new(false),
            batch: std::sync::Arc::default(),
            announced: Mutex::default(),
            steps: Mutex::default(),
        })
    }

    /// Follows a settings save (#755): once no further save came for
    /// [`gitoodo_core::sync::batch::SETTINGS_DEBOUNCE`], the running loops poll again (a sync that
    /// is still running finishes first and is followed by exactly one more), or restart when a
    /// save of the burst changed what a loop reads at its start. Accounts without a loop start one.
    pub fn settings_saved<R: Runtime>(&self, app: &AppHandle<R>, restart: bool) {
        use gitoodo_core::sync::batch::{Apply, SETTINGS_DEBOUNCE};
        let batch = std::sync::Arc::clone(&self.batch);
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let Some(apply) = batch.settle(restart, SETTINGS_DEBOUNCE).await else {
                return;
            };
            let hub = app.state::<Self>();
            tracing::debug!(
                event = "settings_applied",
                component = "sync",
                restart = apply == Apply::Restart
            );
            if apply == Apply::Restart {
                hub.start_all(&app);
                return;
            }
            hub.apply_disabled(&app);
            for account in app.state::<AppState>().snapshot().accounts {
                let running = lock(&hub.loops).contains_key(&account.id);
                if running {
                    hub.wake(&account.id);
                } else {
                    hub.start(&app, account);
                }
            }
        });
    }

    fn disabled_of(&self, account: &str) -> Vec<String> {
        lock(&self.disabled)
            .get(account)
            .cloned()
            .unwrap_or_default()
    }

    /// Listed repos of `account` the orchestrator does not work in (observed or paused): their
    /// approvals are left out (#705). Read on demand, so a changed repo state applies with the
    /// next count; an unreadable file hides nothing.
    fn ungated(&self, account: &str) -> Vec<String> {
        gitoodo_core::orchestration::config::Config::load(&self.dir)
            .map(|config| config.ungated(account))
            .unwrap_or_default()
    }

    /// Repos of `account` whose waiting items count (#897): the ones with the autopilot on; `None`
    /// when every repo counts or the orchestration file cannot be read (nothing is hidden then).
    fn scope(&self, account: &str) -> Option<Vec<String>> {
        if *lock(&self.all_repos) {
            return None;
        }
        gitoodo_core::orchestration::config::Config::load(&self.dir)
            .ok()
            .map(|config| config.autopilot(account))
    }

    /// `visible` without the repos outside the scope and without the items of views whose tray
    /// counter is off (#1376): what reminders and chat notices are about.
    fn counted(&self, account: &str) -> Vec<QuestionEntry> {
        let quiet = self.quiet_of(account);
        within_autopilot(self.visible(account), self.scope(account).as_deref())
            .into_iter()
            .filter(|e| !quiet.contains(&question_key(e)))
            .collect()
    }

    /// Keys of the entries of `account` found only by views whose tray counter is off (#1376).
    fn quiet_of(&self, account: &str) -> HashSet<String> {
        lock(&self.quiet).get(account).cloned().unwrap_or_default()
    }

    /// `entries` without the ones answered through the app since their last activity.
    fn unanswered(&self, account: &str, entries: &[QuestionEntry]) -> Vec<QuestionEntry> {
        let answered = lock(&self.answered);
        let none = LocalAnswers::new();
        let answers = answered.get(account).unwrap_or(&none);
        entries
            .iter()
            .filter(|e| !is_locally_answered(answers, e))
            .cloned()
            .collect()
    }

    /// Questions of `account` as "Fragen an mich" shows them: without the switched-off repos.
    fn visible(&self, account: &str) -> Vec<QuestionEntry> {
        let questions = self.listable(account);
        let viewed = lock(&self.viewed);
        let no_snoozes = SnoozeMarks::new();
        let snoozed = viewed
            .accounts
            .get(account)
            .map_or(&no_snoozes, |a| &a.snoozed);
        without_snoozed(questions, snoozed, OffsetDateTime::now_utc())
    }

    /// What "Fragen an mich" lists for every running account, for a paired phone (`crate::mobile`,
    /// #1839): the visible questions without the ones answered in the app, each with its place in
    /// the list (autopilot scope and approvals as on the desktop and in the counters).
    pub(crate) fn all_listed(&self) -> Vec<(String, Vec<(QuestionEntry, ListPlace)>)> {
        let mut ids: Vec<String> = lock(&self.loops).keys().cloned().collect();
        ids.sort();
        ids.into_iter()
            .map(|id| {
                let open = self.unanswered(&id, &self.visible(&id));
                let scope = self.scope(&id);
                let entries = open
                    .into_iter()
                    .map(|entry| {
                        let place = list_place(&entry, scope.as_deref());
                        (entry, place)
                    })
                    .collect();
                (id, entries)
            })
            .collect()
    }

    /// What a snooze hides for every running account, for a paired phone (#2118): each question
    /// with its wake-up time, earliest first, without the ones answered in the app.
    pub(crate) fn all_snoozed(&self) -> Vec<(String, Vec<SnoozedQuestion>)> {
        let mut ids: Vec<String> = lock(&self.loops).keys().cloned().collect();
        ids.sort();
        ids.into_iter()
            .map(|id| {
                let snoozed = self.snoozed(&id);
                let answered = lock(&self.answered);
                let none = LocalAnswers::new();
                let answers = answered.get(&id).unwrap_or(&none);
                let open = snoozed
                    .into_iter()
                    .filter(|s| !is_locally_answered(answers, &s.entry))
                    .collect();
                (id, open)
            })
            .collect()
    }

    /// The questions of `account` a snooze hides from [`Self::visible`], with their wake-up time.
    fn snoozed(&self, account: &str) -> Vec<SnoozedQuestion> {
        let questions = self.listable(account);
        let viewed = lock(&self.viewed);
        viewed.accounts.get(account).map_or_else(Vec::new, |a| {
            only_snoozed(&questions, &a.snoozed, OffsetDateTime::now_utc())
        })
    }

    /// Questions of `account` without the switched-off and the ungated repos, snoozed ones still in.
    fn listable(&self, account: &str) -> Vec<QuestionEntry> {
        let disabled = self.disabled_of(account);
        let off: Vec<&str> = disabled.iter().map(String::as_str).collect();
        let entries = lock(&self.entries);
        let questions = without_disabled(
            entries.get(account).map_or(&[][..], Vec::as_slice),
            |q| &q.repo,
            &off,
        );
        drop(entries);
        let ungated = self.ungated(account);
        let paused: Vec<&str> = ungated.iter().map(String::as_str).collect();
        without_ungated(questions, &paused)
    }

    /// Takes the switched-off repos from the settings and tells
    /// tray and webview right away, without waiting for the next poll.
    pub fn apply_disabled<R: Runtime>(&self, app: &AppHandle<R>) {
        let settings = app.state::<AppState>().snapshot();
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for repo in &settings.disabled_repos {
            map.entry(repo.account_id.clone())
                .or_default()
                .push(repo.full_name.clone());
        }
        let all = settings.asked_all_repos
            || settings.app_mode == gitoodo_core::store::settings::AppMode::Direct;
        let changed = {
            let mut current = lock(&self.disabled);
            let changed = *current != map;
            *current = map;
            changed
        };
        let scope_changed = {
            let mut current = lock(&self.all_repos);
            let changed = *current != all;
            *current = all;
            changed
        };
        if changed || scope_changed {
            self.republish(app);
        }
    }

    /// Tells tray and webview the counts and every account's snapshot again, e.g. after a repo's
    /// autopilot was switched (#897): what counts depends on it.
    pub fn republish<R: Runtime>(&self, app: &AppHandle<R>) {
        self.publish_counts(app);
        let ids: Vec<String> = lock(&self.loops).keys().cloned().collect();
        for id in ids {
            let error = lock(&self.states).get(&id).and_then(|s| s.error().cloned());
            app.emit(EVENT_SNAPSHOT, self.event_for(&id, error.as_ref()))
                .ok();
        }
    }

    /// Counts and unseen keys of every account with items, from one consistent view.
    /// Lock order: entries, answered, viewed.
    fn tally(&self) -> (Counts, Unseen) {
        let hidden: HashMap<String, Vec<String>> = lock(&self.disabled).clone();
        let quiet: HashMap<String, HashSet<String>> = lock(&self.quiet).clone();
        let config = gitoodo_core::orchestration::config::Config::load(&self.dir).ok();
        let all = *lock(&self.all_repos);
        let entries = lock(&self.entries);
        let answered = lock(&self.answered);
        let viewed = lock(&self.viewed);
        let (none, no_marks, no_snoozes) =
            (LocalAnswers::new(), SeenMarks::new(), SnoozeMarks::new());
        let now = OffsetDateTime::now_utc();
        let mut ids: Vec<&String> = entries.keys().collect();
        ids.sort_unstable();
        let mut unseen = Unseen::new();
        let counts = ids
            .into_iter()
            .map(|id| {
                let off: Vec<&str> = hidden
                    .get(id.as_str())
                    .map_or_else(Vec::new, |v| v.iter().map(String::as_str).collect());
                let questions = without_disabled(
                    entries.get(id).map_or(&[][..], Vec::as_slice),
                    |q| &q.repo,
                    &off,
                );
                let ungated = config.as_ref().map(|c| c.ungated(id)).unwrap_or_default();
                let paused: Vec<&str> = ungated.iter().map(String::as_str).collect();
                let questions = without_ungated(questions, &paused);
                let snoozed = viewed.accounts.get(id).map_or(&no_snoozes, |a| &a.snoozed);
                let questions = without_snoozed(questions, snoozed, now);
                let scope = (!all)
                    .then(|| config.as_ref().map(|c| c.autopilot(id)))
                    .flatten();
                let questions = within_autopilot(questions, scope.as_deref());
                let questions = questions.as_slice();
                let answers = answered.get(id).unwrap_or(&none);
                let marks = viewed.accounts.get(id).map_or(&no_marks, |a| &a.seen);
                let keys = unseen_keys(questions, answers, marks);
                let silent = quiet.get(id.as_str());
                let is_quiet = |key: &String| silent.is_some_and(|s| s.contains(key));
                let quiet_items = questions
                    .iter()
                    .filter(|e| !is_locally_answered(answers, e))
                    .filter(|e| is_quiet(&question_key(e)))
                    .count();
                let quiet_unseen = keys.iter().filter(|k| is_quiet(k)).count();
                let counts = account_counts(questions, answers)
                    .with_unseen(keys.len())
                    .with_quiet(quiet_items, quiet_unseen);
                if !keys.is_empty() {
                    unseen.insert(id.clone(), keys);
                }
                counts
            })
            .sum();
        (counts, unseen)
    }

    /// The repositories the window's sidebar lists for `account` from the sync (#2286): its last
    /// listing, the listing of a poll still running and the dashboard's rows, sorted, switched-off
    /// ones included (the caller leaves them out). The phone's Repositories page lists them.
    pub(crate) fn sidebar_names(&self, account: &str) -> Vec<String> {
        let mut names = lock(&self.repos).get(account).cloned().unwrap_or_default();
        if let Some(steps) = lock(&self.steps).get(account) {
            names.extend(steps.iter().filter_map(|s| s.listed.clone()).flatten());
        }
        if let Some(dashboard) = lock(&self.dashboard).get(account) {
            names.extend(dashboard.rows.iter().map(|r| r.full_name.clone()));
        }
        names.sort();
        names.dedup();
        names
    }

    /// Enabled repos over all accounts from their last listing (a count for the usage statistics).
    pub fn enabled_repo_count(&self) -> usize {
        let lists: Vec<(String, Vec<String>)> = lock(&self.repos)
            .iter()
            .map(|(account, repos)| (account.clone(), repos.clone()))
            .collect();
        lists
            .iter()
            .map(|(account, repos)| {
                let off = self.disabled_of(account);
                repos.iter().filter(|r| !off.contains(r)).count()
            })
            .sum()
    }

    /// The one count behind tray, header badge and tab badges, over all accounts.
    pub fn counts(&self) -> Counts {
        self.tally().0
    }

    /// Sets the tray and tells the webview: both show the same [`Counts`] at the same moment,
    /// together with the unseen items the lists mark.
    pub(crate) fn publish_counts<R: Runtime>(&self, app: &AppHandle<R>) {
        let (counts, unseen) = self.tally();
        show_counts(app, counts);
        app.emit(EVENT_COUNTS, counts).ok();
        app.emit(EVENT_UNSEEN, unseen).ok();
    }

    /// Records that the items `keys` of `account` were visible in the opened list.
    pub(crate) fn mark_seen<R: Runtime>(&self, app: &AppHandle<R>, account: &str, keys: &[String]) {
        let changed = {
            let questions = self.visible(account);
            let mut viewed = lock(&self.viewed);
            let marks = &mut viewed.account_mut(account).seen;
            let mut changed = false;
            for key in keys {
                // The activity time comes from the hub, never from the webview.
                if let Some(activity) = item_activity(&questions, key) {
                    changed |= marks.mark_seen(key, activity);
                }
            }
            if changed {
                self.save_viewed(&viewed);
            }
            changed
        };
        if changed {
            self.publish_counts(app);
        }
    }

    /// Snoozes a question of `account` until `until` (unix seconds); a time in the past wakes it.
    pub(crate) fn snooze<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        account: &str,
        key: &str,
        until: i64,
    ) {
        let now = OffsetDateTime::now_utc();
        let Ok(until) = OffsetDateTime::from_unix_timestamp(until) else {
            return;
        };
        self.change_snooze(app, account, |snoozed| snoozed.snooze(key, until, now));
    }

    /// Wakes a snoozed question of `account` at once.
    pub(crate) fn unsnooze<R: Runtime>(&self, app: &AppHandle<R>, account: &str, key: &str) {
        self.change_snooze(app, account, |snoozed| snoozed.unsnooze(key));
    }

    fn change_snooze<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        account: &str,
        change: impl FnOnce(&mut SnoozeMarks) -> bool,
    ) {
        let changed = {
            let mut viewed = lock(&self.viewed);
            let changed = change(&mut viewed.account_mut(account).snoozed);
            if changed {
                self.save_viewed(&viewed);
            }
            changed
        };
        if changed {
            self.publish_all(app);
            self.arm_wake(app);
        }
    }

    /// Counts, unseen keys and every account's question list, after visibility changed.
    fn publish_all<R: Runtime>(&self, app: &AppHandle<R>) {
        self.publish_counts(app);
        let ids: Vec<String> = lock(&self.entries).keys().cloned().collect();
        for id in ids {
            let error = lock(&self.states).get(&id).and_then(|s| s.error().cloned());
            app.emit(EVENT_SNAPSHOT, self.event_for(&id, error.as_ref()))
                .ok();
        }
    }

    /// Arms one timer for the earliest wake-up, so a snoozed question returns on time without a
    /// poll or restart. Re-arms itself for the next one.
    pub(crate) fn arm_wake<R: Runtime>(&self, app: &AppHandle<R>) {
        let now = OffsetDateTime::now_utc();
        let next = lock(&self.viewed)
            .accounts
            .values()
            .filter_map(|a| a.snoozed.next_wake(now))
            .min();
        let Some(next) = next else {
            *lock(&self.wake_armed) = None;
            return;
        };
        let at = next.unix_timestamp();
        {
            let mut armed = lock(&self.wake_armed);
            if *armed == Some(at) {
                return;
            }
            *armed = Some(at);
        }
        let wait = u64::try_from(at - now.unix_timestamp()).unwrap_or(0) + 1;
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let hub = app.state::<Self>();
            if *lock(&hub.wake_armed) == Some(at) {
                *lock(&hub.wake_armed) = None;
                hub.publish_all(&app);
                hub.arm_wake(&app);
            }
        });
    }

    /// Keeps the seen marks of the account's current items in `viewed.json`.
    fn persist_viewed(&self, account: &str) {
        let entries = lock(&self.entries);
        let keys: HashSet<String> = entries
            .get(account)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(question_key)
            .collect();
        let mut viewed = lock(&self.viewed);
        let state = viewed.account_mut(account);
        state.seen.retain(|key| keys.contains(key));
        state
            .snoozed
            .prune(OffsetDateTime::now_utc(), |key| keys.contains(key));
        self.save_viewed(&viewed);
    }

    fn save_viewed(&self, viewed: &ViewedState) {
        // Best effort: a failed write only risks items showing as new again after a restart.
        if let Err(err) = store::save_viewed(&self.dir, viewed) {
            tracing::warn!(event = "viewed_save_failed", component = "sync", error = %err);
        }
    }

    /// Drops `repo#number` of `account` after the app closed it, and tells tray and webview at
    /// once instead of waiting for the next poll (which no longer lists it).
    pub(crate) fn remove_closed<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        account: &str,
        repo: &str,
        number: u64,
    ) {
        if let Some(entries) = lock(&self.entries).get_mut(account) {
            entries.retain(|e| !(e.repo == repo && e.number == number));
        }
        self.publish_counts(app);
        let error = lock(&self.states)
            .get(account)
            .and_then(|s| s.error().cloned());
        app.emit(EVENT_SNAPSHOT, self.event_for(account, error.as_ref()))
            .ok();
    }

    /// Shows the new `body` of `repo#number` (and its checklist) at once, after the app ticked an
    /// item of a task; the next poll confirms it.
    pub(crate) fn replace_body<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        account: &str,
        repo: &str,
        number: u64,
        body: &str,
    ) {
        if let Some(entry) = lock(&self.entries).get_mut(account).and_then(|entries| {
            entries
                .iter_mut()
                .find(|e| e.repo == repo && e.number == number)
        }) {
            body.clone_into(&mut entry.body);
            entry.checklist = gitoodo_core::human_task::checklist(body);
        }
        let error = lock(&self.states)
            .get(account)
            .and_then(|s| s.error().cloned());
        app.emit(EVENT_SNAPSHOT, self.event_for(account, error.as_ref()))
            .ok();
    }

    /// Hides `repo#number` from the counts after `by` posted `at` on it. Returns the mark it
    /// replaced, so a failed post can put it back (#941).
    pub(crate) fn mark_answered(
        &self,
        account: &str,
        repo: &str,
        number: u64,
        at: OffsetDateTime,
        by: AnsweredBy,
    ) -> PreviousMark {
        let at = lock(&self.answered)
            .entry(account.to_owned())
            .or_default()
            .insert((repo.to_owned(), number), at);
        let by = lock(&self.answered_by).insert(item_id(account, repo, number), by);
        PreviousMark { at, by }
    }

    /// Undoes an optimistic [`Self::mark_answered`] after the post failed: `previous` is the mark
    /// it replaced (`at: None`: the question is open again).
    pub(crate) fn restore_answered(
        &self,
        account: &str,
        repo: &str,
        number: u64,
        previous: PreviousMark,
    ) {
        let mut answered = lock(&self.answered);
        let answers = answered.entry(account.to_owned()).or_default();
        let key = (repo.to_owned(), number);
        match previous.at {
            Some(at) => answers.insert(key, at),
            None => answers.remove(&key),
        };
        drop(answered);
        let id = item_id(account, repo, number);
        let mut by = lock(&self.answered_by);
        match previous.by {
            Some(origin) => by.insert(id, origin),
            None => by.remove(&id),
        };
    }

    /// Who answered `repo#number` through the app since its last activity (#1873): `Some` while
    /// its mark still covers the question as last fetched, so a second answer is refused.
    pub(crate) fn answered_now(
        &self,
        account: &str,
        repo: &str,
        number: u64,
    ) -> Option<AnsweredBy> {
        let entry = lock(&self.entries)
            .get(account)?
            .iter()
            .find(|e| e.repo == repo && e.number == number)
            .cloned()?;
        let answered = lock(&self.answered);
        if !is_locally_answered(answered.get(account)?, &entry) {
            return None;
        }
        drop(answered);
        Some(
            lock(&self.answered_by)
                .get(&item_id(account, repo, number))
                .cloned()
                .unwrap_or(AnsweredBy::Computer),
        )
    }

    /// The `answered` event for `repo#number` in `state`, with the core's mark as it is now.
    pub(crate) fn answer_event(
        &self,
        account: &str,
        repo: &str,
        number: u64,
        state: AnswerState,
        by: AnsweredBy,
    ) -> AnswerEvent {
        let at = lock(&self.answered)
            .get(account)
            .and_then(|a| a.get(&(repo.to_owned(), number)).copied())
            .and_then(rfc3339);
        AnswerEvent {
            account: account.to_owned(),
            repo: repo.to_owned(),
            number,
            state,
            at,
            by,
            action: AnswerAction::Answer,
        }
    }

    /// Takes an item a client closed or finished out of every list at once (#1876): the core's
    /// mark hides it from the counters and the phone's list, the snapshot from the windows, and
    /// the `answered` event says who did what.
    pub(crate) fn publish_done<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        account: &str,
        repo: &str,
        number: u64,
        action: AnswerAction,
        by: AnsweredBy,
    ) {
        let event = self.take_done(account, repo, number, action, by);
        self.remove_closed(app, account, repo, number);
        app.emit(EVENT_ANSWERED, &event).ok();
    }

    /// The state part of [`Self::publish_done`]: marks the item, drops it from the account's list
    /// and returns the event for the windows.
    fn take_done(
        &self,
        account: &str,
        repo: &str,
        number: u64,
        action: AnswerAction,
        by: AnsweredBy,
    ) -> AnswerEvent {
        self.mark_answered(account, repo, number, OffsetDateTime::now_utc(), by.clone());
        if let Some(entries) = lock(&self.entries).get_mut(account) {
            entries.retain(|e| !(e.repo == repo && e.number == number));
        }
        AnswerEvent {
            action,
            ..self.answer_event(account, repo, number, AnswerState::Answered, by)
        }
    }

    /// Tells every window about an answer from any client (#1873) and republishes the counts.
    pub(crate) fn publish_answer<R: Runtime>(&self, app: &AppHandle<R>, event: &AnswerEvent) {
        app.emit(EVENT_ANSWERED, event).ok();
        self.publish_counts(app);
    }

    /// Every mark the app holds now, for a window that opens after the answers were sent.
    pub(crate) fn answer_marks(&self) -> Vec<AnswerEvent> {
        let answered = lock(&self.answered);
        let by = lock(&self.answered_by);
        let mut marks: Vec<AnswerEvent> = answered
            .iter()
            .flat_map(|(account, answers)| {
                answers.iter().map(|((repo, number), at)| AnswerEvent {
                    account: account.clone(),
                    repo: repo.clone(),
                    number: *number,
                    state: AnswerState::Answered,
                    at: rfc3339(*at),
                    by: by
                        .get(&item_id(account, repo, *number))
                        .cloned()
                        .unwrap_or(AnsweredBy::Computer),
                    action: AnswerAction::Answer,
                })
            })
            .collect();
        marks.sort_by(|a, b| (&a.account, &a.repo, a.number).cmp(&(&b.account, &b.repo, b.number)));
        marks
    }

    fn event_for(&self, account: &str, error: Option<&FetchError>) -> SnapshotEvent {
        let disabled = self.disabled_of(account);
        let off: Vec<&str> = disabled.iter().map(String::as_str).collect();
        let questions = self.visible(account);
        let dashboard: Vec<RepoCounts> = lock(&self.dashboard)
            .get(account)
            .map(|d| without_disabled(&d.rows, |r| &r.full_name, &off))
            .unwrap_or_default();
        let listed = lock(&self.repos).get(account).cloned();
        let repos = listed
            .as_ref()
            .map(|r| without_disabled(r, |n| n.as_str(), &off));
        let hidden = listed
            .as_ref()
            .zip(repos.as_ref())
            .map(|(all, shown)| all.len().saturating_sub(shown.len()));
        SnapshotEvent {
            account: account.to_owned(),
            questions,
            dashboard,
            error: error.map(error_text),
            cause: error.map(FetchError::cause),
            repos,
            hidden,
            synced: lock(&self.states).contains_key(account),
            rows_pending: !lock(&self.dashboard).contains_key(account),
            autopilot: self.scope(account),
            snoozed: self.snoozed(account),
        }
    }

    /// Applies `change` to the account's sync status and returns the event payload.
    fn update_status(&self, account: &str, change: impl FnOnce(&mut SyncStatus)) -> SyncStateEvent {
        let mut all = lock(&self.status);
        let entry = all
            .entry(account.to_owned())
            .or_insert_with(|| SyncStatus::new(account));
        change(entry);
        let account_status = entry.clone();
        let list = sorted(&all);
        SyncStateEvent {
            account: account_status,
            overall: overall(&list),
        }
    }

    fn persist_seen(&self, account: &str, seen: &store::AccountSeen) {
        let mut all = lock(&self.seen);
        *all.account_mut(account) = seen.clone();
        // Best effort: a failed write only risks a repeated notification after a restart.
        store::save_seen(&self.dir, &all).ok();
    }

    /// Clears the account's error right after its token was replaced: the banner about a
    /// rejected token goes at once instead of after the next poll, which judges the new token.
    pub fn clear_error<R: Runtime>(&self, app: &AppHandle<R>, account: &str) {
        if let Some(state) = lock(&self.states).get_mut(account) {
            state.forget_error();
        }
        let event = self.update_status(account, SyncStatus::forget_error);
        app.emit(EVENT_SYNC_FINISHED, event).ok();
        app.emit(EVENT_SNAPSHOT, self.event_for(account, None)).ok();
    }

    /// Starts (or restarts) the loop of `account`.
    pub fn start<R: Runtime>(&self, app: &AppHandle<R>, account: AccountConfig) {
        self.stop(&account.id);
        let settings = app.state::<AppState>().snapshot();
        let control = ControlHandles::default();
        lock(&self.loops).insert(account.id.clone(), control.clone());
        let seen = lock(&self.seen).account_mut(&account.id).clone();
        let config = LoopConfig {
            account: account.id.clone(),
            host: gitoodo_core::logging::host_of(&account.base_url),
            interval: settings.poll_interval(),
            enabled: settings.notifications.clone(),
        };
        let fetch_app = app.clone();
        let step_app = app.clone();
        let fetch_account_cfg = account.clone();
        tauri::async_runtime::spawn(run_account_loop(
            config,
            seen,
            move |_| {
                let app = fetch_app.clone();
                let account = fetch_account_cfg.clone();
                async move {
                    let event = app
                        .state::<Self>()
                        .update_status(&account.id, SyncStatus::start);
                    tracing::debug!(
                        event = "sync_state",
                        component = "sync",
                        account_id = %account.id,
                        running = true
                    );
                    app.emit(EVENT_SYNC_STARTED, event).ok();
                    poll(&app, &account).await
                }
            },
            move |outcome, state, seen| {
                let hub = step_app.state::<Self>();
                lock(&hub.states).insert(account.id.clone(), state.clone());
                hub.persist_seen(&account.id, seen);
                hub.publish_counts(&step_app);
                hub.arm_wake(&step_app);
                let finished = hub.update_status(&account.id, |s| {
                    s.finish(outcome.error.as_ref().map_or(Ok(()), Err), now_ms());
                });
                tracing::debug!(
                    event = "sync_state",
                    component = "sync",
                    account_id = %account.id,
                    running = false,
                    ok = outcome.error.is_none()
                );
                step_app.emit(EVENT_SYNC_FINISHED, finished).ok();
                step_app
                    .emit(
                        EVENT_SNAPSHOT,
                        hub.event_for(&account.id, outcome.error.as_ref()),
                    )
                    .ok();
                if outcome.error.is_some() {
                    crate::rating::record_error(&step_app);
                }
                if outcome.error.is_none() {
                    crate::rating::after_poll(&step_app);
                    let entries = hub.counted(&account.id);
                    let open = hub.unanswered(&account.id, &entries);
                    crate::reminder::after_poll(&step_app, &account.id, &open);
                    crate::chat::after_poll(&step_app, &account.id, entries);
                }
                let texts = crate::texts::current(&step_app);
                let scope = hub.scope(&account.id);
                let toasts =
                    within_scope(hub.not_announced(outcome.toasts.clone()), scope.as_deref());
                for toast in &toasts {
                    let (title, body) = toast_text(toast, &texts);
                    crate::notify::show(&step_app, title, body, Some(toast_target(toast)));
                }
                // The same news to the paired phones' apps (#1897).
                if !toasts.is_empty() {
                    let entries = hub.counted(&account.id);
                    crate::mobile::push(&step_app, push_notices(&toasts, &entries));
                }
            },
            control,
        ));
    }

    /// Starts one loop per configured account.
    pub fn start_all<R: Runtime>(&self, app: &AppHandle<R>) {
        self.apply_disabled(app);
        // A pure worker account (#764) only writes for the orchestrator; it is no repo source.
        let config =
            gitoodo_core::orchestration::config::Config::load(app.state::<AppState>().dir())
                .unwrap_or_default();
        for account in app.state::<AppState>().snapshot().accounts {
            if !config.worker_only(&account.id) {
                self.start(app, account);
            }
        }
    }

    /// Marks every account's dashboard outdated, so the next poll rebuilds it with the current
    /// label mapping and stale threshold instead of waiting for [`DASHBOARD_EVERY`].
    pub fn outdate_dashboards(&self) {
        for rows in lock(&self.dashboard).values_mut() {
            rows.outdated = true;
        }
    }

    /// Stops the loop and forgets the account's snapshot (account removed or restarted).
    pub fn stop(&self, id: &str) {
        if let Some(control) = lock(&self.loops).remove(id) {
            control.stop.notify_one();
        }
    }

    /// Stops the loop of a removed account and clears everything kept for it.
    pub fn forget<R: Runtime>(&self, app: &AppHandle<R>, id: &str) {
        self.stop(id);
        lock(&self.states).remove(id);
        lock(&self.entries).remove(id);
        lock(&self.quiet).remove(id);
        lock(&self.dashboard).remove(id);
        lock(&self.polled_once).remove(id);
        lock(&self.repos).remove(id);
        lock(&self.listed_at).remove(id);
        lock(&self.status).remove(id);
        lock(&self.disabled).remove(id);
        lock(&self.answered).remove(id);
        lock(&self.answered_by).retain(|(account, _, _), _| account != id);
        app.state::<crate::reminder::ReminderStore>()
            .forget_account(id);
        let mut seen = lock(&self.seen);
        seen.remove_account(id);
        store::save_seen(&self.dir, &seen).ok();
        drop(seen);
        let mut viewed = lock(&self.viewed);
        viewed.remove_account(id);
        self.save_viewed(&viewed);
        drop(viewed);
        self.publish_counts(app);
    }

    /// Title and link of an open item, as last fetched.
    pub(crate) fn title_and_url(
        &self,
        account: &str,
        repo: &str,
        number: u64,
    ) -> Option<(String, String)> {
        lock(&self.entries)
            .get(account)?
            .iter()
            .find(|e| e.repo == repo && e.number == number)
            .map(|e| (e.title.clone(), e.url.clone()))
    }

    /// The question card `block_id` of an open item, as last fetched.
    pub(crate) fn block(
        &self,
        account: &str,
        repo: &str,
        number: u64,
        block_id: &str,
    ) -> Option<QuestionBlock> {
        lock(&self.entries)
            .get(account)?
            .iter()
            .find(|e| e.repo == repo && e.number == number)?
            .blocks
            .iter()
            .find(|b| b.id == block_id)
            .cloned()
    }

    /// The account whose last repo listing includes `repo` (`owner/name`), for alerts written
    /// before they named their account.
    pub(crate) fn account_listing(&self, repo: &str) -> Option<String> {
        let repos = lock(&self.repos);
        let mut accounts: Vec<&String> = repos
            .iter()
            .filter(|(_, names)| names.iter().any(|n| n == repo))
            .map(|(account, _)| account)
            .collect();
        accounts.sort_unstable();
        accounts.first().map(|a| (*a).clone())
    }

    /// `repo#number` of `account` as "Fragen an mich" shows it, if it is listed there.
    pub(crate) fn visible_entry(
        &self,
        account: &str,
        repo: &str,
        number: u64,
    ) -> Option<QuestionEntry> {
        self.visible(account)
            .into_iter()
            .find(|e| e.repo == repo && e.number == number)
    }

    /// Replaces what the last poll knew of `repo#number` with `entry` (`None`: it no longer waits
    /// for the user). Only for an account that was polled before; the first poll lists it anyway.
    fn put_entry(&self, account: &str, repo: &str, number: u64, entry: Option<QuestionEntry>) {
        let mut entries = lock(&self.entries);
        let Some(list) = entries.get_mut(account) else {
            return;
        };
        let at = list
            .iter()
            .position(|e| e.repo == repo && e.number == number);
        match (at, entry) {
            (Some(at), Some(entry)) => list[at] = entry,
            (None, Some(entry)) => list.push(entry),
            (Some(at), None) => {
                list.remove(at);
            }
            (None, None) => {}
        }
    }

    /// Reads `repo#number` of `account` again right away (#939) and tells tray and webview: the
    /// dispatcher reported a question there, and the list should have it before the notification.
    /// `None` when the account or repo is not watched or the read failed (logged without detail
    /// beyond its category); the next poll then finds it.
    pub(crate) async fn refresh_issue<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        account_id: &str,
        repo: &str,
        number: u64,
    ) -> Option<IssueRead> {
        let settings = app.state::<AppState>().snapshot();
        let account = settings.accounts.iter().find(|a| a.id == account_id)?;
        let off = settings
            .disabled_repos
            .iter()
            .any(|r| r.account_id == account_id && r.full_name == repo);
        if off {
            return None;
        }
        let adapter = app.state::<Accounts>().adapter(account).ok()?;
        let orchestrator = orchestrator_logins(app, &settings, account);
        let asking = asking_of(app, &settings, account);
        let read = fetch_issue(
            adapter.as_ref(),
            &account.base_url,
            &account.id,
            &settings.views,
            repo,
            number,
            (&orchestrator, Some(&asking)),
        )
        .await;
        let read = match read {
            Ok(read) => read,
            Err(err) => {
                tracing::warn!(
                    event = "sync.issue_refresh_failed",
                    component = "sync",
                    account_id = %account_id,
                    error = %error_text(&err),
                    "reading the asked issue again failed"
                );
                return None;
            }
        };
        self.put_entry(account_id, repo, number, read.entry.clone());
        let key = format!("q:{repo}#{number}");
        let mut quiet = lock(&self.quiet);
        let keys = quiet.entry(account_id.to_owned()).or_default();
        if read.quiet {
            keys.insert(key);
        } else {
            keys.remove(&key);
        }
        drop(quiet);
        self.publish_counts(app);
        let error = lock(&self.states)
            .get(account_id)
            .and_then(|s| s.error().cloned());
        app.emit(EVENT_SNAPSHOT, self.event_for(account_id, error.as_ref()))
            .ok();
        Some(read)
    }

    /// Records that the dispatcher's notification announced `repo#number` of `account`.
    pub(crate) fn announced(&self, account: &str, repo: &str, number: u64) {
        let mut announced = lock(&self.announced);
        announced.retain(|_, at| at.elapsed() < ANNOUNCED_FOR);
        announced.insert(
            (account.to_owned(), repo.to_owned(), number),
            Instant::now(),
        );
    }

    /// `toasts` without the questions the dispatcher's notification announced already.
    fn not_announced(&self, toasts: Vec<Toast>) -> Vec<Toast> {
        let announced = lock(&self.announced);
        toasts
            .into_iter()
            .filter(|toast| match toast {
                Toast::Item {
                    account,
                    item: ToastItem::Question { repo, number, .. },
                } => announced
                    .get(&(account.clone(), repo.clone(), *number))
                    .is_none_or(|at| at.elapsed() >= ANNOUNCED_FOR),
                Toast::Summary { .. } => true,
            })
            .collect()
    }

    /// Takes a successful listing of `account`'s repos (`names` sorted as
    /// [`repo_list::sorted_names`]) and returns what changed. When the list differs from the one
    /// known, the webview hears [`EVENT_REPO_LIST`], and with `snapshot` also the account's
    /// snapshot (filters and sidebar list the new repos without waiting for a poll).
    pub(crate) fn note_listing<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        account: &str,
        names: Vec<String>,
        snapshot: bool,
    ) -> RepoListChange {
        let (changed, change) = self.take_listing(account, &names);
        // Names kept here that the forge renamed follow the rename (#2524).
        crate::repo_renames::check(app, account, &names);
        if !change.is_empty() {
            tracing::info!(
                event = "repo_list_changed",
                component = "sync",
                account,
                added = change.added.len(),
                removed = change.removed.len(),
            );
        }
        if changed {
            app.emit(
                EVENT_REPO_LIST,
                RepoListEvent {
                    account: account.to_owned(),
                    repos: names,
                    change: change.clone(),
                },
            )
            .ok();
            if snapshot && lock(&self.loops).contains_key(account) {
                let error = lock(&self.states)
                    .get(account)
                    .and_then(|s| s.error().cloned());
                app.emit(EVENT_SNAPSHOT, self.event_for(account, error.as_ref()))
                    .ok();
            }
        }
        change
    }

    /// Stores `names` as `account`'s listing: whether it differs from the one known (the first
    /// listing always does) and which repos were added or removed.
    fn take_listing(&self, account: &str, names: &[String]) -> (bool, RepoListChange) {
        let mut repos = lock(&self.repos);
        let previous = repos.get(account);
        let changed = previous.is_none_or(|p| p.as_slice() != names);
        let change = repo_list::diff(previous.map(Vec::as_slice), names);
        if changed {
            repos.insert(account.to_owned(), names.to_vec());
        }
        drop(repos);
        lock(&self.listed_at).insert(account.to_owned(), Instant::now());
        (changed, change)
    }

    /// Age of `account`'s last successful listing; `None` before the first.
    /// Keeps a step of a running poll for a window that opens later ([`get_repo_progress`]).
    fn note_step(&self, event: &RepoProgress) {
        let mut steps = lock(&self.steps);
        let list = steps.entry(event.account.clone()).or_default();
        if event.listed.is_some() {
            list.clear();
        }
        list.push(event.clone());
    }

    fn listing_age(&self, account: &str) -> Option<Duration> {
        lock(&self.listed_at).get(account).map(Instant::elapsed)
    }

    /// Polls one account now.
    pub(crate) fn wake(&self, account: &str) {
        if let Some(control) = lock(&self.loops).get(account) {
            control.wake.notify_one();
        }
    }

    /// A change the user just made on the forge (an answer, a priority, a new task, a release
    /// focus …): the app's poll of `account` and the classifier's poll both run now, so the
    /// dispatcher's next push round places with the change instead of waiting out the
    /// classifier's interval (`docs/startup.md`, "Next sync").
    pub(crate) async fn changed(&self, account: &str) {
        self.wake(account);
        crate::service_access::poll_classifier_now().await;
    }

    /// Polls every account now.
    pub fn wake_all(&self) {
        for control in lock(&self.loops).values() {
            control.wake.notify_one();
        }
    }
}

async fn poll<R: Runtime>(
    app: &AppHandle<R>,
    account: &AccountConfig,
) -> Result<gitoodo_core::sync::Snapshot, FetchError> {
    let adapter = app.state::<Accounts>().poll_adapter(account)?;
    let settings = app.state::<AppState>().snapshot();
    let disabled: Vec<&str> = settings
        .disabled_repos
        .iter()
        .filter(|r| r.account_id == account.id)
        .map(|r| r.full_name.as_str())
        .collect();
    let views = &settings.views;
    let status_mapping = settings
        .status_mapping
        .get(&account.id)
        .cloned()
        .unwrap_or_default();
    let hub = app.state::<SyncHub>();
    let last = lock(&hub.dashboard)
        .get(&account.id)
        .map(|d| (d.at.elapsed(), d.outdated));
    let first = lock(&hub.polled_once).insert(account.id.clone());
    let (with_dashboard, again) = dashboard_plan(last, first);
    let orchestrator = orchestrator_logins(app, &settings, account);
    // The label names and branch prefix that tell a person's pull outside Gitoodo's care.
    let config =
        gitoodo_core::orchestration::config::Config::load(app.state::<AppState>().dir()).ok();
    let care = config
        .as_ref()
        .map(|c| (&c.profile, c.dispatch.branch_prefix.as_str()));
    // What the dispatcher did with orphaned pull requests (adopted, asked, left).
    let orphans = gitoodo_core::paths::state_dir()
        .map(|dir| gitoodo_core::care_order::orphan::Book::load(&dir))
        .unwrap_or_default();
    let asking = asking_of(app, &settings, account);
    let progress_app = app.clone();
    let progress = move |step: FetchStep| {
        let event = RepoProgress::of(&account.id, step);
        progress_app.state::<SyncHub>().note_step(&event);
        progress_app.emit(EVENT_REPO_PROGRESS, event).ok();
    };
    let result = fetch_account(
        adapter.as_ref(),
        &account.base_url,
        &account.id,
        views,
        FetchOptions {
            disabled: &disabled,
            status_mapping: &status_mapping,
            stale: &settings.stale,
            with_dashboard,
            orchestrator: &orchestrator,
            care,
            orphans: Some(&orphans),
            asking: Some(&asking),
            progress: Some(&progress),
        },
    )
    .await?;
    if let Some(answers) = lock(&hub.answered).get_mut(&account.id) {
        prune_answers(answers, &result.entries);
        lock(&hub.answered_by).retain(|(id, repo, number), _| {
            id != &account.id || answers.contains_key(&(repo.clone(), *number))
        });
    }
    lock(&hub.entries).insert(account.id.clone(), result.entries);
    lock(&hub.quiet).insert(account.id.clone(), result.quiet.into_iter().collect());
    hub.persist_viewed(&account.id);
    // The poll's own snapshot follows, so the listing only tells the repo list.
    hub.note_listing(app, &account.id, result.listed, false);
    if let Some(rows) = result.dashboard {
        lock(&hub.dashboard).insert(
            account.id.clone(),
            DashboardRows {
                rows,
                at: Instant::now(),
                outdated: false,
            },
        );
    }
    if again {
        // The loop's next wait returns at once: the rows follow right after this snapshot.
        hub.wake(&account.id);
    }
    Ok(result.snapshot)
}

/// Logins of the separate orchestrator accounts for `account`: items they opened do not wait for
/// the user (#709, #764).
fn orchestrator_logins<R: Runtime>(
    app: &AppHandle<R>,
    settings: &gitoodo_core::store::Settings,
    account: &AccountConfig,
) -> Vec<String> {
    gitoodo_core::orchestration::config::Config::load(app.state::<AppState>().dir())
        .map(|config| {
            gitoodo_core::orchestration::acting::orchestrator_logins(
                &config,
                &settings.accounts,
                account,
            )
        })
        .unwrap_or_default()
}

/// Who `account`'s questions are for and its repository rules (#1511): "Fragen an mich" lists
/// what names the asked login, also a worker card that named an agent account or a placeholder.
fn asking_of<R: Runtime>(
    app: &AppHandle<R>,
    settings: &gitoodo_core::store::Settings,
    account: &AccountConfig,
) -> gitoodo_core::addressee::Asking {
    let repos = gitoodo_core::orchestration::config::Config::load(app.state::<AppState>().dir())
        .map(|config| {
            config
                .repos
                .into_iter()
                .filter(|r| r.account_id == account.id)
                .collect()
        })
        .unwrap_or_default();
    gitoodo_core::addressee::Asking {
        asked: gitoodo_core::addressee::asked_login(settings, account),
        repos,
    }
}

/// Where a click on a sync notification leads (#939): the new question's card, or "Fragen an
/// mich" for a summary of several.
#[must_use]
pub fn toast_target(toast: &Toast) -> NotifyTarget {
    match toast {
        Toast::Item {
            account,
            item: ToastItem::Question { repo, number, .. },
        } => NotifyTarget::Question {
            account: account.clone(),
            repo: repo.clone(),
            number: *number,
        },
        Toast::Summary { .. } => NotifyTarget::Questions,
    }
}

fn error_text(err: &FetchError) -> String {
    err.to_string()
}

/// The push messages to the paired phones for the toasts of one poll (#1897): one per new item,
/// an approval when the list bundles it as one (#705), and one for a summary.
#[must_use]
pub fn push_notices(toasts: &[Toast], entries: &[QuestionEntry]) -> Vec<PushNotice> {
    toasts
        .iter()
        .map(|toast| match toast {
            Toast::Item {
                account,
                item:
                    ToastItem::Question {
                        repo,
                        number,
                        title,
                    },
            } => {
                let approval = entries
                    .iter()
                    .any(|e| e.repo == *repo && e.number == *number && is_approval(e));
                PushNotice {
                    kind: if approval {
                        PushKind::Approval
                    } else {
                        PushKind::Question
                    },
                    account: account.clone(),
                    item: Some(PushItem {
                        repo: repo.clone(),
                        number: *number,
                        title: title.clone(),
                    }),
                    count: 1,
                    waiting: None,
                }
            }
            Toast::Summary {
                account, questions, ..
            } => PushNotice {
                kind: PushKind::Question,
                account: account.clone(),
                item: None,
                count: *questions,
                waiting: None,
            },
        })
        .collect()
}

/// Text of a system notification in the UI language: `(title, body)`.
#[must_use]
pub fn toast_text(toast: &Toast, texts: &UiTexts) -> (String, String) {
    match toast {
        Toast::Item {
            item:
                ToastItem::Question {
                    repo,
                    number,
                    title,
                },
            ..
        } => (
            texts.toast_question.clone(),
            format!("{repo}#{} {title}", texts.number(number)),
        ),
        Toast::Summary { questions, .. } => (
            "Gitoodo".to_owned(),
            texts.fill(&texts.toast_summary, &[("questions", *questions as u64)]),
        ),
    }
}

/// "Sync now": every account's app poll and the classifier's poll run immediately.
#[tauri::command]
pub async fn sync_now(hub: State<'_, SyncHub>) -> Result<(), crate::error::CmdError> {
    hub.wake_all();
    crate::service_access::poll_classifier_now().await;
    Ok(())
}

/// Lists the repos of every account again and tells what changed through
/// [`EVENT_REPO_LIST`]. On window focus (`force` false) only accounts whose last listing is older
/// than [`repo_list::FOCUS_REFRESH_AFTER`] ask the forge; one request per account and page. An
/// account that fails keeps its last list: a temporary error never drops a repo.
#[tauri::command]
pub async fn refresh_repo_lists(app: AppHandle, force: bool) -> Vec<RepoListEvent> {
    let accounts = app.state::<AppState>().snapshot().accounts;
    let mut found = Vec::new();
    for account in accounts {
        let hub = app.state::<SyncHub>();
        if !force && !repo_list::focus_refresh_due(hub.listing_age(&account.id)) {
            continue;
        }
        let Ok(adapter) = app.state::<Accounts>().adapter(&account) else {
            continue;
        };
        match adapter.list_repos().await {
            Ok(repos) => {
                let names = repo_list::sorted_names(&repos);
                let change = hub.note_listing(&app, &account.id, names.clone(), true);
                found.push(RepoListEvent {
                    account: account.id.clone(),
                    repos: names,
                    change,
                });
            }
            Err(err) => tracing::debug!(
                event = "repo_list_refresh_failed",
                component = "sync",
                account = %account.id,
                error = %err,
            ),
        }
    }
    found
}

/// Current counts, for a webview that opened after the last `counts` event.
#[tauri::command]
pub fn get_counts(hub: State<'_, SyncHub>) -> Counts {
    hub.counts()
}

/// The window's "needs you" number (header pill and sidebar badge), so tray title and Dock badge
/// show the same number (docs/counters.md).
#[tauri::command]
pub fn set_needs_you<R: Runtime>(app: AppHandle<R>, hub: State<'_, SyncHub>, count: u32) {
    if crate::tray::report_needs_you(count) {
        show_counts(&app, hub.counts());
    }
}

/// Current unseen items, for a webview that opened after the last [`EVENT_UNSEEN`].
#[tauri::command]
pub fn get_unseen(hub: State<'_, SyncHub>) -> Unseen {
    hub.tally().1
}

/// Marks items as seen: they were visible in the opened list (`keys` as in [`Unseen`]).
#[tauri::command]
pub fn mark_seen<R: Runtime>(
    app: AppHandle<R>,
    hub: State<'_, SyncHub>,
    account: String,
    keys: Vec<String>,
) {
    // Nothing is marked while the window is hidden.
    if crate::tray::main_visible(&app) {
        hub.mark_seen(&app, &account, &keys);
    }
}

/// Snoozes a question until `until` (unix seconds): it leaves the list and the counts and
/// returns by itself at that time. Persisted locally in `viewed.json`.
#[tauri::command]
pub fn snooze_question<R: Runtime>(
    app: AppHandle<R>,
    hub: State<'_, SyncHub>,
    account: String,
    key: String,
    until: i64,
) {
    hub.snooze(&app, &account, &key, until);
}

/// Wakes a snoozed question at once.
#[tauri::command]
pub fn unsnooze_question<R: Runtime>(
    app: AppHandle<R>,
    hub: State<'_, SyncHub>,
    account: String,
    key: String,
) {
    hub.unsnooze(&app, &account, &key);
}

/// The steps of the running polls so far, for a webview that opened after their events (#1421):
/// without them its start dialog would not know an account listed its repositories.
#[tauri::command]
pub fn get_repo_progress(hub: State<'_, SyncHub>) -> Vec<RepoProgress> {
    let steps = lock(&hub.steps);
    let mut accounts: Vec<&String> = steps.keys().collect();
    accounts.sort();
    accounts
        .into_iter()
        .flat_map(|account| steps[account].iter().cloned())
        .collect()
}

/// Last known questions per account, for a webview that opened after the last event.
#[tauri::command]
pub fn get_snapshots(hub: State<'_, SyncHub>) -> Vec<SnapshotEvent> {
    let ids: Vec<String> = lock(&hub.loops).keys().cloned().collect();
    ids.iter()
        .map(|id| {
            let error = lock(&hub.states).get(id).and_then(|s| s.error().cloned());
            hub.event_for(id, error.as_ref())
        })
        .collect()
}

fn sorted(all: &HashMap<String, SyncStatus>) -> Vec<SyncStatus> {
    let mut list: Vec<SyncStatus> = all.values().cloned().collect();
    list.sort_by(|a, b| a.account.cmp(&b.account));
    list
}

/// Sync state per account and overall, for a webview that opened after the last event.
#[tauri::command]
pub fn get_sync_state(hub: State<'_, SyncHub>) -> SyncState {
    let ids: Vec<String> = lock(&hub.loops).keys().cloned().collect();
    let all = lock(&hub.status);
    let mut accounts: Vec<SyncStatus> = ids
        .iter()
        .map(|id| all.get(id).cloned().unwrap_or_else(|| SyncStatus::new(id)))
        .collect();
    accounts.sort_by(|a, b| a.account.cmp(&b.account));
    SyncState {
        overall: overall(&accounts),
        accounts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #940: the window learns each step of a poll as JSON with names only.
    #[test]
    fn repo_progress_names_each_step() {
        let json = |step| serde_json::to_value(RepoProgress::of("acc", step)).expect("json");
        assert_eq!(
            json(FetchStep::Listed(vec!["o/a".into()])),
            serde_json::json!({"account": "acc", "listed": ["o/a"], "reading": null,
                "pass": null, "repo": null, "row": null, "failed": false})
        );
        assert_eq!(
            json(FetchStep::Reading {
                name: "o/a".into(),
                pass: ReadPass::Issues
            }),
            serde_json::json!({"account": "acc", "listed": null, "reading": "o/a",
                "pass": "issues", "repo": null, "row": null, "failed": false})
        );
        assert_eq!(
            json(FetchStep::Repo {
                name: "o/b".into(),
                row: None,
                failed: true
            }),
            serde_json::json!({"account": "acc", "listed": null, "reading": null,
                "pass": null, "repo": "o/b", "row": null, "failed": true})
        );
    }

    fn phone() -> AnsweredBy {
        AnsweredBy::Phone {
            name: "Phone · Browser".into(),
        }
    }

    fn waiting(number: u64, since: OffsetDateTime) -> QuestionEntry {
        QuestionEntry {
            repo: "o/r".into(),
            number,
            title: "Which database?".into(),
            author: String::new(),
            url: String::new(),
            last_commenter: String::new(),
            waiting_since: since,
            blocks: Vec::new(),
            kind: gitoodo_core::model::IssueKind::Issue,
            body: String::new(),
            comments: Vec::new(),
            checklist: Vec::new(),
            history: Default::default(),
        }
    }

    /// #1897: every toast of a poll becomes one push; a summary carries no item.
    #[test]
    fn toasts_become_push_notices() {
        let toasts = vec![
            Toast::Item {
                account: "a".into(),
                item: ToastItem::Question {
                    repo: "o/r".into(),
                    number: 4,
                    title: "Which database?".into(),
                },
            },
            Toast::Summary {
                account: "a".into(),
                questions: 5,
                repos: vec!["o/r".into()],
            },
        ];
        let notices = push_notices(&toasts, &[waiting(4, OffsetDateTime::now_utc())]);
        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0].kind, PushKind::Question);
        assert_eq!(notices[0].item.as_ref().map(|i| i.number), Some(4));
        assert_eq!((notices[1].item.is_none(), notices[1].count), (true, 5));
    }

    fn temp_hub(tag: &str) -> SyncHub {
        let dir = std::env::temp_dir().join(format!("gitoodo-sync-{tag}-{}", std::process::id()));
        SyncHub::load(dir).expect("hub")
    }

    /// #1873: a phone's answer is told to the windows with the core's mark at every step, and a
    /// failed post takes the mark back on every client.
    #[test]
    fn answer_events_carry_the_core_mark_for_every_client() {
        let hub = temp_hub("1873-events");
        let now = OffsetDateTime::now_utc();
        let previous = hub.mark_answered("a", "o/r", 7, now, phone());
        let sending = hub.answer_event("a", "o/r", 7, AnswerState::Sending, phone());
        assert_eq!(sending.at, rfc3339(now));
        assert_eq!(
            serde_json::to_value(&sending).unwrap()["by"],
            serde_json::json!({ "via": "phone", "name": "Phone · Browser" })
        );
        assert_eq!(
            hub.answer_marks(),
            vec![AnswerEvent {
                state: AnswerState::Answered,
                ..sending
            }]
        );
        hub.restore_answered("a", "o/r", 7, previous);
        let failed = hub.answer_event("a", "o/r", 7, AnswerState::Failed, phone());
        assert_eq!(
            failed.at, None,
            "the question is open again on every client"
        );
        assert_eq!(serde_json::to_value(&failed).unwrap()["state"], "failed");
        assert!(hub.answer_marks().is_empty());
    }

    /// #1873: while a mark covers the question as last fetched, a second answer is refused and
    /// names the first one's client; newer activity opens it again.
    #[test]
    fn a_marked_question_refuses_a_second_answer_until_it_waits_again() {
        let hub = temp_hub("1873-refuse");
        let asked = OffsetDateTime::UNIX_EPOCH;
        lock(&hub.entries).insert("a".into(), vec![waiting(7, asked)]);
        assert_eq!(hub.answered_now("a", "o/r", 7), None);
        hub.mark_answered("a", "o/r", 7, asked + time::Duration::hours(1), phone());
        assert_eq!(hub.answered_now("a", "o/r", 7), Some(phone()));
        assert_eq!(hub.answered_now("a", "o/r", 8), None);
        // A new question in the same issue after the answer: open again.
        lock(&hub.entries).insert(
            "a".into(),
            vec![waiting(7, asked + time::Duration::hours(2))],
        );
        assert_eq!(hub.answered_now("a", "o/r", 7), None);
    }

    /// #1873: two clients answering at the same moment post once. The second waits for the
    /// item's lock, then finds the first one's mark; a failed first post lets it through.
    #[tokio::test]
    async fn simultaneous_answers_post_once_and_a_failed_one_lets_the_next_through() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let hub = Arc::new(temp_hub("1873-race"));
        lock(&hub.entries).insert("a".into(), vec![waiting(7, OffsetDateTime::UNIX_EPOCH)]);
        // The flow of `crate::answer::answer_card`, with a post that succeeds or fails.
        async fn answer(
            hub: &SyncHub,
            by: AnsweredBy,
            ok: bool,
            posts: &AtomicUsize,
        ) -> &'static str {
            let _turn = hub.answer_locks.take("a\u{0}o/r#7").await;
            if hub.answered_now("a", "o/r", 7).is_some() {
                return "refused";
            }
            let previous = hub.mark_answered("a", "o/r", 7, OffsetDateTime::now_utc(), by);
            tokio::time::sleep(Duration::from_millis(5)).await;
            posts.fetch_add(1, Ordering::SeqCst);
            if ok {
                "posted"
            } else {
                hub.restore_answered("a", "o/r", 7, previous);
                "failed"
            }
        }
        let posts = Arc::new(AtomicUsize::new(0));
        let run = |by: AnsweredBy, ok: bool| {
            let (hub, posts) = (Arc::clone(&hub), Arc::clone(&posts));
            tokio::spawn(async move { answer(&hub, by, ok, &posts).await })
        };
        let (first, second) = (run(AnsweredBy::Computer, true), run(phone(), true));
        let mut outcomes = [first.await.unwrap(), second.await.unwrap()];
        outcomes.sort_unstable();
        assert_eq!(outcomes, ["posted", "refused"]);
        assert_eq!(posts.load(Ordering::SeqCst), 1);
        assert_eq!(hub.answer_locks.busy(), 0);

        // A failing first post: the mark is gone again, so the waiting answer goes out.
        lock(&hub.answered).clear();
        lock(&hub.answered_by).clear();
        let failing = run(AnsweredBy::Computer, false);
        tokio::task::yield_now().await;
        let next = run(phone(), true);
        assert_eq!(failing.await.unwrap(), "failed");
        assert_eq!(next.await.unwrap(), "posted");
        assert_eq!(hub.answered_now("a", "o/r", 7), Some(phone()));
    }

    /// #1873: the phone's list version changes when any client answers and again when the post
    /// fails, so an open phone reloads at its next check.
    #[test]
    fn the_phone_list_version_follows_answers_and_failures() {
        let hub = temp_hub("1873-version");
        lock(&hub.entries).insert("a".into(), vec![waiting(7, OffsetDateTime::UNIX_EPOCH)]);
        let version = |hub: &SyncHub| {
            let open = hub.unanswered("a", &hub.visible("a"));
            gitoodo_core::mobile::list_version(&serde_json::to_value(open).unwrap())
        };
        let before = version(&hub);
        let previous = hub.mark_answered(
            "a",
            "o/r",
            7,
            OffsetDateTime::now_utc(),
            AnsweredBy::Computer,
        );
        let answered = version(&hub);
        assert_ne!(before, answered);
        hub.restore_answered("a", "o/r", 7, previous);
        assert_eq!(version(&hub), before);
    }

    #[test]
    fn a_close_from_the_phone_leaves_every_list_and_names_the_phone() {
        let hub = temp_hub("1876-done");
        lock(&hub.entries).insert(
            "a".into(),
            vec![
                waiting(7, OffsetDateTime::UNIX_EPOCH),
                waiting(8, OffsetDateTime::UNIX_EPOCH),
            ],
        );
        let phone_list = |hub: &SyncHub| {
            let open = hub.unanswered("a", &hub.visible("a"));
            serde_json::to_value(open).unwrap()
        };
        let before = gitoodo_core::mobile::list_version(&phone_list(&hub));
        let event = hub.take_done("a", "o/r", 7, AnswerAction::Close, phone());
        let after = phone_list(&hub);
        assert_ne!(gitoodo_core::mobile::list_version(&after), before);
        assert_eq!(after.as_array().unwrap().len(), 1, "only #8 is left");
        assert_eq!(after[0]["number"], 8);
        let wire = serde_json::to_value(&event).unwrap();
        assert_eq!(wire["action"], "close");
        assert_eq!(wire["state"], "answered");
        assert_eq!(wire["by"]["via"], "phone");
        assert!(event.at.is_some(), "the windows hide it at once");
        let handed = hub.take_done("a", "o/r", 8, AnswerAction::HandBack, AnsweredBy::Computer);
        assert_eq!(
            serde_json::to_value(&handed).unwrap()["action"],
            "hand_back"
        );
        assert_eq!(phone_list(&hub), serde_json::json!([]));
    }

    /// #941: an answer hides its question while it is posted; a failed post puts back exactly
    /// what was there before (nothing, or the earlier answer).
    #[test]
    fn a_failed_post_restores_the_earlier_mark() {
        let hub = temp_hub("941");
        let earlier = OffsetDateTime::UNIX_EPOCH;
        let now = OffsetDateTime::now_utc();
        let mark = |hub: &SyncHub| {
            lock(&hub.answered)
                .get("a")
                .and_then(|m| m.get(&("o/r".to_owned(), 7)).copied())
        };

        let previous = hub.mark_answered("a", "o/r", 7, now, AnsweredBy::Computer);
        assert_eq!(previous.at, None);
        assert_eq!(mark(&hub), Some(now));
        hub.restore_answered("a", "o/r", 7, previous);
        assert_eq!(mark(&hub), None);
        assert!(lock(&hub.answered_by).is_empty());

        hub.mark_answered("a", "o/r", 7, earlier, AnsweredBy::Computer);
        let previous = hub.mark_answered("a", "o/r", 7, now, phone());
        hub.restore_answered("a", "o/r", 7, previous);
        assert_eq!(mark(&hub), Some(earlier));
        assert_eq!(
            lock(&hub.answered_by).get(&item_id("a", "o/r", 7)),
            Some(&AnsweredBy::Computer)
        );
    }

    /// #1421: the steps of a running poll stay for a window that opens later.
    #[test]
    fn a_window_that_opens_late_gets_the_steps_of_the_running_poll() {
        let dir = std::env::temp_dir().join(format!("gitoodo-sync-steps-{}", std::process::id()));
        let hub = SyncHub::load(dir).expect("hub");
        let names = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        hub.note_step(&RepoProgress::of("b", FetchStep::Listed(names(&["o/x"]))));
        hub.note_step(&RepoProgress::of("a", FetchStep::Listed(names(&["o/old"]))));
        // A new poll of `a` lists again: its steps start over.
        hub.note_step(&RepoProgress::of(
            "a",
            FetchStep::Listed(names(&["o/r", "o/s"])),
        ));
        hub.note_step(&RepoProgress::of(
            "a",
            FetchStep::Repo {
                name: "o/r".into(),
                row: None,
                failed: false,
            },
        ));
        let steps = lock(&hub.steps);
        let a = &steps["a"];
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].listed, Some(names(&["o/r", "o/s"])));
        assert_eq!(a[1].repo.as_deref(), Some("o/r"));
        assert_eq!(steps["b"].len(), 1);
    }

    /// The phone's Repositories page lists what the sidebar lists (#2286): the last listing and
    /// the listing of a poll still running, once each and sorted, switched-off ones included.
    #[test]
    fn sidebar_names_join_the_listing_and_a_running_poll() {
        let dir = std::env::temp_dir().join(format!("gitoodo-sync-sidebar-{}", std::process::id()));
        let hub = SyncHub::load(dir).expect("hub");
        let names = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(hub.sidebar_names("a").is_empty());
        hub.take_listing("a", &names(&["o/b", "o/off"]));
        lock(&hub.disabled).insert("a".into(), names(&["o/off"]));
        hub.note_step(&RepoProgress::of(
            "a",
            FetchStep::Listed(names(&["o/new", "o/b"])),
        ));
        hub.note_step(&RepoProgress::of(
            "other",
            FetchStep::Listed(names(&["x/y"])),
        ));
        assert_eq!(hub.sidebar_names("a"), names(&["o/b", "o/new", "o/off"]));
        assert_eq!(hub.sidebar_names("other"), names(&["x/y"]));
        assert!(hub.sidebar_names("none").is_empty());
    }

    /// A repo created on the forge counts as new with the next listing, a removed one as
    /// gone; the first listing and an unchanged one report nothing, and the time of the listing
    /// decides when focusing the window lists again.
    #[test]
    fn listings_report_added_and_removed_repos() {
        let dir =
            std::env::temp_dir().join(format!("gitoodo-sync-repo-list-{}", std::process::id()));
        let hub = SyncHub::load(dir).expect("hub");
        let names = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(hub.listing_age("a"), None);

        let (changed, change) = hub.take_listing("a", &names(&["o/a", "o/b"]));
        assert!(changed);
        assert!(change.is_empty());
        assert!(
            hub.listing_age("a")
                .is_some_and(|age| age < Duration::from_secs(5))
        );

        let (changed, change) = hub.take_listing("a", &names(&["o/a", "o/b"]));
        assert!(!changed);
        assert!(change.is_empty());

        let (changed, change) = hub.take_listing("a", &names(&["o/a", "o/new"]));
        assert!(changed);
        assert_eq!(change.added, names(&["o/new"]));
        assert_eq!(change.removed, names(&["o/b"]));
        // The repo list feeds the snapshot: the new repo is there, the removed one is not.
        assert_eq!(
            hub.event_for("a", None).repos,
            Some(names(&["o/a", "o/new"]))
        );
        assert_eq!(hub.event_for("a", None).hidden, Some(0));
        // A hidden repo leaves the list and is counted, so the app can say why it shows fewer
        // repos than the forge account has; a hidden name the forge no longer lists is not.
        lock(&hub.disabled).insert("a".into(), names(&["o/new", "o/gone"]));
        let event = hub.event_for("a", None);
        assert_eq!(event.repos, Some(names(&["o/a"])));
        assert_eq!(event.hidden, Some(1));
        assert_eq!(hub.event_for("b", None).hidden, None);
        let json = serde_json::to_value(RepoListEvent {
            account: "a".into(),
            repos: names(&["o/a", "o/new"]),
            change,
        })
        .expect("json");
        assert_eq!(
            json,
            serde_json::json!({"account": "a", "repos": ["o/a", "o/new"],
                "added": ["o/new"], "removed": ["o/b"]})
        );
    }

    /// A start waited for every repo's label counts (46–119 s for 36 repos): the first poll
    /// leaves them out and the next one follows at once with them.
    #[test]
    fn the_first_poll_leaves_the_dashboard_to_the_next_one_right_after() {
        assert_eq!(dashboard_plan(None, true), (false, true));
        assert_eq!(dashboard_plan(None, false), (true, false));
        let fresh = Some((Duration::from_secs(10), false));
        assert_eq!(dashboard_plan(fresh, true), (false, false));
        assert_eq!(dashboard_plan(fresh, false), (false, false));
        assert_eq!(
            dashboard_plan(Some((DASHBOARD_EVERY, false)), false),
            (true, false)
        );
    }

    #[test]
    fn dashboard_is_due_when_missing_outdated_or_old() {
        let fresh = Duration::from_secs(10);
        let cases = [
            (None, true),
            (Some((fresh, false)), false),
            (Some((fresh, true)), true),
            (Some((DASHBOARD_EVERY, false)), true),
        ];
        for (last, due) in cases {
            assert_eq!(dashboard_due(last), due, "{last:?}");
        }
    }

    #[test]
    fn question_toast_names_repo_number_and_title() {
        let toast = Toast::Item {
            account: "a".into(),
            item: ToastItem::Question {
                repo: "o/r".into(),
                number: 7,
                title: "Ship?".into(),
            },
        };
        assert_eq!(
            toast_text(&toast, &UiTexts::default()),
            ("New question".to_owned(), "o/r#7 Ship?".to_owned())
        );
        let summary = Toast::Summary {
            account: "a".into(),
            questions: 4,
            repos: Vec::new(),
        };
        assert_eq!(
            toast_text(&summary, &UiTexts::default()).1,
            "New questions: 4"
        );
    }

    /// #939: a click on a sync notification opens the question, or the list for a summary.
    #[test]
    fn a_sync_notification_leads_to_its_question() {
        let toast = Toast::Item {
            account: "a".into(),
            item: ToastItem::Question {
                repo: "o/r".into(),
                number: 7,
                title: "Ship?".into(),
            },
        };
        assert_eq!(
            toast_target(&toast),
            NotifyTarget::Question {
                account: "a".into(),
                repo: "o/r".into(),
                number: 7,
            }
        );
        let summary = Toast::Summary {
            account: "a".into(),
            questions: 4,
            repos: Vec::new(),
        };
        assert_eq!(toast_target(&summary), NotifyTarget::Questions);
    }

    /// #939: a question the dispatcher announced is not announced again by the poll that finds
    /// it; the read of one issue updates only that issue.
    #[test]
    fn an_announced_question_is_not_announced_twice() {
        let dir = std::env::temp_dir().join(format!("gitoodo-sync-939-{}", std::process::id()));
        let hub = SyncHub::load(dir).expect("hub");
        let toast = |number| Toast::Item {
            account: "a".into(),
            item: ToastItem::Question {
                repo: "o/r".into(),
                number,
                title: String::new(),
            },
        };
        hub.announced("a", "o/r", 7);
        let left = hub.not_announced(vec![toast(7), toast(8)]);
        assert_eq!(left, vec![toast(8)]);

        lock(&hub.repos).insert("b".into(), vec!["o/r".into()]);
        assert_eq!(hub.account_listing("o/r").as_deref(), Some("b"));
        assert_eq!(hub.account_listing("o/other"), None);

        let entry = |number, title: &str| QuestionEntry {
            repo: "o/r".into(),
            number,
            title: title.into(),
            author: String::new(),
            url: String::new(),
            last_commenter: String::new(),
            waiting_since: OffsetDateTime::UNIX_EPOCH,
            blocks: Vec::new(),
            kind: gitoodo_core::model::IssueKind::Issue,
            body: String::new(),
            comments: Vec::new(),
            checklist: Vec::new(),
            history: Default::default(),
        };
        // An account that was never polled is left to its first poll.
        hub.put_entry("a", "o/r", 7, Some(entry(7, "new")));
        assert!(!lock(&hub.entries).contains_key("a"));
        lock(&hub.entries).insert("a".into(), vec![entry(1, "other")]);
        hub.put_entry("a", "o/r", 7, Some(entry(7, "asked")));
        hub.put_entry("a", "o/r", 7, Some(entry(7, "asked again")));
        let titles = |hub: &SyncHub| -> Vec<String> {
            lock(&hub.entries)["a"]
                .iter()
                .map(|e| e.title.clone())
                .collect()
        };
        assert_eq!(titles(&hub), ["other", "asked again"]);
        hub.put_entry("a", "o/r", 7, None);
        assert_eq!(titles(&hub), ["other"]);

        // #1376: items only a view without the tray counter finds count in the window, the tray
        // leaves them out, and reminders and chat notices are not about them.
        *lock(&hub.all_repos) = true;
        lock(&hub.entries).insert("a".into(), vec![entry(1, "loud"), entry(2, "quiet")]);
        lock(&hub.quiet).insert("a".into(), HashSet::from(["q:o/r#2".to_owned()]));
        let counts = hub.counts();
        assert_eq!(counts.total, 2);
        assert_eq!((counts.quiet, counts.quiet_unseen), (1, 1));
        assert_eq!(counts.tray_total(counts.total), 1);
        assert_eq!(counts.tray_unseen(), 1);
        let counted: Vec<u64> = hub.counted("a").iter().map(|e| e.number).collect();
        assert_eq!(counted, [1]);
    }

    #[test]
    fn rate_limit_text_has_no_detail() {
        assert_eq!(
            error_text(&FetchError::RateLimited { retry_after: None }),
            "rate limited"
        );
    }
}
