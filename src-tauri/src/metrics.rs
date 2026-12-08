//! Overview metrics (#482): weekly throughput and median lead time of the repositories the
//! overview currently shows, read from forge issue data only. Closed-issue listings are kept for a
//! few minutes per repository so changing the overview filter does not refetch everything.
//!
//! Loop metrics (#702) and the weekly review (#707): answer times, answers from the app,
//! answerers, first reactions, waiting approvals, merged pulls. Read with the user's own token
//! from the user's own forge and computed here; nothing is sent anywhere else.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::thread_cache::{Key, Progress, ThreadCache};
use gitoodo_core::forge::{ForgeAdapter, ForgeError};
use gitoodo_core::metrics::loops::{self, DailyActivity, LoopMetrics};
use gitoodo_core::metrics::threads::{self, Forge, RepoThreads};
use gitoodo_core::metrics::{self, IssueTimes, Throughput};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::State;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::Semaphore;

const FRESH_FOR: Duration = Duration::from_secs(10 * 60);

/// One repository of the overview's scope.
#[derive(Debug, Deserialize)]
pub struct ScopeRepo {
    account: String,
    repo: String,
}

struct Cached {
    fetched: Instant,
    since: OffsetDateTime,
    issues: Vec<IssueTimes>,
}

static CACHE: LazyLock<Mutex<HashMap<(String, String), Cached>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cached(key: &(String, String), since: OffsetDateTime) -> Option<Vec<IssueTimes>> {
    let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache
        .get(key)
        .filter(|c| c.fetched.elapsed() < FRESH_FOR && c.since <= since)
        .map(|c| c.issues.clone())
}

fn instant(value: &str) -> Result<OffsetDateTime, CmdError> {
    OffsetDateTime::parse(value, &Rfc3339).map_err(|_| CmdError::UnexpectedResponse)
}

/// Issues closed per week (`weeks` are the local week starts as RFC 3339 instants, oldest first)
/// up to `end`, and their median lead time, across `repos`. Repositories that vanished, are not
/// readable or whose forge lacks the listing are left out instead of failing the whole scope.
#[tauri::command]
pub async fn overview_metrics(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    repos: Vec<ScopeRepo>,
    weeks: Vec<String>,
    end: String,
) -> Result<Throughput, CmdError> {
    let starts = weeks
        .iter()
        .map(|w| instant(w))
        .collect::<Result<Vec<_>, _>>()?;
    let end = instant(&end)?;
    let Some(&since) = starts.first() else {
        return Ok(metrics::derive(&[], &[], end));
    };
    let mut scope: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for r in repos {
        scope.entry(r.account).or_default().insert(r.repo);
    }
    let mut issues = Vec::new();
    for (account, names) in scope {
        let mut missing = Vec::new();
        for name in names {
            let key = (account.clone(), name);
            match cached(&key, since) {
                Some(hit) => issues.extend(hit),
                None => missing.push(key),
            }
        }
        if missing.is_empty() {
            continue;
        }
        let adapter = adapter_of(&accounts, &state, &account)?;
        let known = adapter.list_repos().await.map_err(map_forge)?;
        for key in missing {
            let Some(repo) = known.iter().find(|r| r.full_name == key.1) else {
                continue;
            };
            let fetched = match adapter.closed_issue_times(repo, since).await {
                Ok(list) => list,
                Err(
                    ForgeError::NotFound
                    | ForgeError::Forbidden { .. }
                    | ForgeError::Rejected { status: 501, .. },
                ) => Vec::new(),
                Err(other) => return Err(map_forge(other)),
            };
            issues.extend(fetched.iter().copied());
            CACHE.lock().unwrap_or_else(PoisonError::into_inner).insert(
                key,
                Cached {
                    fetched: Instant::now(),
                    since,
                    issues: fetched,
                },
            );
        }
    }
    Ok(metrics::derive(&issues, &starts, end))
}

/// Longest window the loop metrics accept, in days.
const MAX_DAYS: u32 = 90;

/// Most days the dashboard's activity accepts: the heat map's year of weeks (#485), the running
/// one included, plus a spare week.
const MAX_ACTIVITY_DAYS: usize = 54 * 7;

/// The user's own logins: those of the configured accounts.
fn my_logins(state: &AppState) -> Vec<String> {
    state
        .snapshot()
        .accounts
        .iter()
        .map(|a| a.login.clone())
        .collect()
}

/// Loop metrics of `repos` for each window in `days` (e.g. `[7, 30]`) ending at `end` (RFC 3339).
/// The user's own logins are those of the configured accounts.
#[tauri::command]
pub async fn loop_metrics(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    repos: Vec<ScopeRepo>,
    days: Vec<u32>,
    end: String,
) -> Result<LoopMetrics, CmdError> {
    let end = instant(&end)?;
    let days: Vec<u32> = days.into_iter().map(|d| d.clamp(1, MAX_DAYS)).collect();
    let longest = days.iter().copied().max().unwrap_or(1);
    let since = end - time::Duration::days(i64::from(longest));
    let me = my_logins(&state);
    let keys = keys_of(repos);
    read(&accounts, &state, &keys, since);
    // The weekly review and the loop panel want whole numbers: wait for every read, which the
    // per-repository budget bounds.
    settle(&keys, REPO_BUDGET + LIST_BUDGET + Duration::from_secs(5)).await;
    let (threads, _) = THREADS.snapshot(&keys, since);
    Ok(loops::derive(&threads, &me, &days, end))
}

/// The dashboard's activity plus how far the reads behind it are.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityReport {
    #[serde(flatten)]
    activity: DailyActivity,
    progress: Progress,
}

/// The overview dashboard's daily activity (#736, #485): closed issues, merged pulls, answered
/// questions and the questions left waiting per local day. `days` are the local midnights as
/// RFC 3339 instants, oldest first (at most [`MAX_ACTIVITY_DAYS`]; older ones are dropped), and
/// `end` is now. The answer count and median cover only the answers from `facts_from` on (the
/// first day when left out), so the heat map's year comes with the answer time of the last
/// weeks. Shares the thread cache of the loop metrics.
///
/// Answers after at most [`FIRST_WAIT`] with what is read so far (#337): the threads of the
/// repositories done, from the disk copy of the last run, and the progress. While
/// `progress.pending` is above zero the caller asks again; repositories whose read failed are
/// left out and named in `progress.failed`.
#[tauri::command]
pub async fn activity_metrics(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    repos: Vec<ScopeRepo>,
    days: Vec<String>,
    facts_from: Option<String>,
    end: String,
) -> Result<ActivityReport, CmdError> {
    let mut starts = days
        .iter()
        .map(|d| instant(d))
        .collect::<Result<Vec<_>, _>>()?;
    let drop = starts.len().saturating_sub(MAX_ACTIVITY_DAYS);
    starts.drain(..drop);
    let end = instant(&end)?;
    let facts_from = facts_from.as_deref().map(instant).transpose()?;
    let me = my_logins(&state);
    let Some(&since) = starts.first() else {
        return Ok(ActivityReport {
            activity: loops::daily(&[], &me, &[], end, end),
            progress: Progress::default(),
        });
    };
    let keys = keys_of(repos);
    read(&accounts, &state, &keys, since);
    settle(&keys, FIRST_WAIT).await;
    let (threads, progress) = THREADS.snapshot(&keys, since);
    Ok(ActivityReport {
        activity: loops::daily(&threads, &me, &starts, facts_from.unwrap_or(since), end),
        progress,
    })
}

/// Shared by every read of the loop metrics and the activity.
static THREADS: LazyLock<ThreadCache> = LazyLock::new(|| {
    let dir = if cfg!(feature = "test-access") {
        None
    } else {
        gitoodo_core::paths::state_dir()
            .ok()
            .map(|d| d.join("metrics-threads"))
    };
    ThreadCache::new(dir)
});

/// Forge requests of these reads in flight at once, across all repositories and accounts. A
/// self-hosted Forgejo answered a 36-repository first read fastest with 2–4 (#337); more only
/// queue up on its side.
const PARALLEL: usize = 3;
static GATE: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(PARALLEL)));

/// How far back the cached threads reach: beyond the longest window asked for, so the loop
/// metrics (90 days) and the activity (a year of days for the heat map, #485) share one copy per
/// repository instead of reading it twice.
const WINDOW: time::Duration = time::Duration::days(54 * 7 + 1);
/// Longest time one repository's read may take before it counts as failed.
const REPO_BUDGET: Duration = Duration::from_secs(120);
/// Longest time the repository listing of one account may take.
const LIST_BUDGET: Duration = Duration::from_secs(30);
/// Longest time an activity call waits before it answers with what is there.
const FIRST_WAIT: Duration = Duration::from_millis(1500);

fn keys_of(repos: Vec<ScopeRepo>) -> Vec<Key> {
    let set: BTreeSet<Key> = repos.into_iter().map(|r| (r.account, r.repo)).collect();
    set.into_iter().collect()
}

/// Waits until no repository of `keys` is being read, or `budget` is over.
async fn settle(keys: &[Key], budget: Duration) {
    let start = Instant::now();
    while THREADS.pending(keys) > 0 && start.elapsed() < budget {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Starts the background reads of the repositories of `keys` whose copy is missing or stale.
fn read(accounts: &Accounts, state: &AppState, keys: &[Key], since: OffsetDateTime) {
    let floor = (OffsetDateTime::now_utc() - WINDOW).min(since);
    let mut by_account: BTreeMap<String, Vec<(Key, Option<RepoThreads>)>> = BTreeMap::new();
    for (key, copy) in THREADS.claim(keys, since, Instant::now()) {
        by_account
            .entry(key.0.clone())
            .or_default()
            .push((key, copy));
    }
    for (account, items) in by_account {
        match adapter_of(accounts, state, &account) {
            Ok(adapter) => {
                tauri::async_runtime::spawn(read_account(Arc::from(adapter), items, floor));
            }
            Err(err) => {
                tracing::warn!(event = "metrics_read", result = "no_adapter", error = %err, "metrics not read");
                for (key, _) in items {
                    THREADS.finish(&key, None, Instant::now());
                }
            }
        }
    }
}

/// Reads the claimed repositories of one account, all at once behind the shared gate.
async fn read_account(
    adapter: Arc<dyn ForgeAdapter>,
    items: Vec<(Key, Option<RepoThreads>)>,
    since: OffsetDateTime,
) {
    let listed = tokio::time::timeout(LIST_BUDGET, async {
        let _permit = GATE.acquire().await;
        adapter.list_repos().await
    })
    .await;
    let known = match listed {
        Ok(Ok(known)) => known,
        failed => {
            let error = match failed {
                Ok(Err(err)) => err.category(),
                _ => "timeout",
            };
            tracing::warn!(
                event = "metrics_read",
                result = "list_failed",
                error,
                "repositories not listed"
            );
            for (key, _) in items {
                THREADS.finish(&key, None, Instant::now());
            }
            return;
        }
    };
    let source = Arc::new(Forge(adapter));
    let mut tasks = tokio::task::JoinSet::new();
    for (key, copy) in items {
        let Some(repo) = known.iter().find(|r| r.full_name == key.1).cloned() else {
            // Vanished or no longer readable: nothing to count.
            THREADS.finish(&key, Some(empty(since)), Instant::now());
            continue;
        };
        let source = source.clone();
        tasks.spawn(async move {
            let mut guard = Unfinished(Some(key));
            let started = OffsetDateTime::now_utc();
            let read = tokio::time::timeout(
                REPO_BUDGET,
                threads::refresh(source, &repo, copy, since, started, &GATE),
            )
            .await;
            let result = match read {
                Ok(Ok(data)) => Some(data),
                // Not readable or not offered by this forge: left out, as before.
                Ok(Err(
                    ForgeError::NotFound
                    | ForgeError::Forbidden { .. }
                    | ForgeError::Rejected { status: 501, .. },
                )) => Some(empty(since)),
                Ok(Err(err)) => {
                    tracing::warn!(
                        event = "metrics_read",
                        result = "failed",
                        error = err.category(),
                        "repository not read"
                    );
                    None
                }
                Err(_) => {
                    tracing::warn!(
                        event = "metrics_read",
                        result = "timeout",
                        "repository not read in time"
                    );
                    None
                }
            };
            let Some(key) = guard.0.take() else {
                return;
            };
            // The disk copy is written off the async workers.
            let _ = tokio::task::spawn_blocking(move || {
                THREADS.finish(&key, result, Instant::now());
            })
            .await;
        });
    }
    while tasks.join_next().await.is_some() {}
}

/// Marks a read failed if its task ends without finishing it (a panic), so no repository stays
/// pending for ever.
struct Unfinished(Option<Key>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(key) = self.0.take() {
            THREADS.finish(&key, None, Instant::now());
        }
    }
}

fn empty(since: OffsetDateTime) -> RepoThreads {
    RepoThreads {
        since,
        checked: OffsetDateTime::now_utc(),
        threads: Vec::new(),
    }
}
