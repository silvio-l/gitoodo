//! Background clones of the picked repos (#755). The onboarding no longer waits for each clone:
//! it queues them here and goes on, and shows the progress per repo and in total. At most
//! [`PARALLEL`] clones run at a time; each is a partial clone (`--filter=blob:none`) that borrows
//! objects from a checkout the home scan found (`--reference-if-able`). Cancelling stops the git
//! process and removes the half-written folder; nothing that was there before is touched, since
//! only a missing or empty folder is cloned into.

use crate::accounts::Accounts;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use crate::orchestrator::cli;
use gitoodo_core::repo_clone::{self, CloneState};
use gitoodo_core::worker_pr::{push_username, remote_url};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Manager, State};

/// Clones running at the same time.
pub const PARALLEL: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

/// One queued clone, as the frontend asks for it.
#[derive(Debug, Clone, Deserialize)]
pub struct CloneRequest {
    pub account: String,
    pub repo: String,
    /// The forge's size in KiB, to weigh the total; `None` counts as an average repo.
    pub size_kb: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobView {
    account: String,
    repo: String,
    state: JobState,
    percent: u8,
    /// Token-free reason of a failure.
    error: Option<String>,
}

/// All clones of this session and the total progress weighted by size.
#[derive(Debug, Clone, Serialize)]
pub struct ClonesStatus {
    jobs: Vec<JobView>,
    percent: u8,
    /// Whether any clone is queued or running.
    active: bool,
}

struct Job {
    request: CloneRequest,
    state: JobState,
    percent: u8,
    error: Option<String>,
    abort: Option<tauri::async_runtime::JoinHandle<()>>,
    /// The folder this clone writes; removed again when it is cancelled.
    dest: Option<PathBuf>,
}

#[derive(Default)]
pub struct Clones(Arc<Mutex<Vec<Job>>>);

fn lock(jobs: &Mutex<Vec<Job>>) -> MutexGuard<'_, Vec<Job>> {
    jobs.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Total progress: each job weighs its size (unknown sizes the average of the known ones).
fn total(jobs: &[(Option<u64>, JobState, u8)]) -> u8 {
    let known: Vec<u64> = jobs
        .iter()
        .filter(|j| j.1 != JobState::Cancelled)
        .filter_map(|j| j.0)
        .collect();
    let average = if known.is_empty() {
        1
    } else {
        (known.iter().sum::<u64>() / known.len() as u64).max(1)
    };
    let (mut done, mut all) = (0u128, 0u128);
    for &(size, state, percent) in jobs {
        if state == JobState::Cancelled {
            continue;
        }
        let weight = u128::from(size.unwrap_or(average).max(1));
        let share = match state {
            JobState::Done | JobState::Failed => 100,
            _ => u128::from(percent.min(100)),
        };
        done += weight * share;
        all += weight * 100;
    }
    if all == 0 {
        return 100;
    }
    u8::try_from(done * 100 / all).unwrap_or(100)
}

impl Clones {
    fn status(&self) -> ClonesStatus {
        let jobs = lock(&self.0);
        let weights: Vec<_> = jobs
            .iter()
            .map(|j| (j.request.size_kb, j.state, j.percent))
            .collect();
        ClonesStatus {
            percent: total(&weights),
            active: jobs
                .iter()
                .any(|j| matches!(j.state, JobState::Queued | JobState::Running)),
            jobs: jobs
                .iter()
                .map(|j| JobView {
                    account: j.request.account.clone(),
                    repo: j.request.repo.clone(),
                    state: j.state,
                    percent: j.percent,
                    error: j.error.clone(),
                })
                .collect(),
        }
    }
}

/// Starts queued jobs while fewer than [`PARALLEL`] run.
fn pump(app: &AppHandle) {
    let clones = app.state::<Clones>();
    let mut jobs = lock(&clones.0);
    let running = jobs.iter().filter(|j| j.state == JobState::Running).count();
    for index in jobs
        .iter()
        .enumerate()
        .filter(|(_, j)| j.state == JobState::Queued)
        .map(|(i, _)| i)
        .take(PARALLEL.saturating_sub(running))
        .collect::<Vec<_>>()
    {
        let job = &mut jobs[index];
        job.state = JobState::Running;
        let request = job.request.clone();
        let (app2, shared) = (app.clone(), Arc::clone(&clones.0));
        job.abort = Some(tauri::async_runtime::spawn(async move {
            let result = run(&app2, &shared, index, &request).await;
            {
                let mut jobs = lock(&shared);
                if let Some(job) = jobs.get_mut(index).filter(|j| j.state == JobState::Running) {
                    match result {
                        Ok(()) => {
                            job.state = JobState::Done;
                            job.percent = 100;
                        }
                        Err(e) => {
                            job.state = JobState::Failed;
                            job.error = Some(e);
                        }
                    }
                    job.abort = None;
                }
            }
            match lock(&shared).get(index).map(|j| j.state) {
                Some(JobState::Done) => tracing::info!(
                    event = "clone_finished",
                    component = "clones",
                    repo = %request.repo
                ),
                Some(JobState::Failed) => tracing::warn!(
                    event = "clone_failed",
                    component = "clones",
                    repo = %request.repo
                ),
                _ => {}
            }
            pump(&app2);
        }));
    }
}

/// Clones one repo where the dispatcher will look for it; a copy already there counts as done.
async fn run(
    app: &AppHandle,
    shared: &Arc<Mutex<Vec<Job>>>,
    index: usize,
    request: &CloneRequest,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    let config = orchestration(&state).map_err(|e| e.to_string())?;
    let account = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == request.account)
        .ok_or("unknown account")?;
    let home = crate::copies::home();
    let dir = config
        .local_copy(&home, &account.id, &account.base_url, &request.repo)
        .path;
    let (inspected, base, name) = (dir.clone(), account.base_url.clone(), request.repo.clone());
    let now = tauri::async_runtime::spawn_blocking(move || {
        repo_clone::decide(&repo_clone::inspect(&inspected), &base, &name)
    })
    .await
    .map_err(|e| e.to_string())?;
    match now {
        CloneState::Ready => return Ok(()),
        CloneState::Missing => {}
        _ => {
            return Err(format!(
                "{} already holds something else; left as it is",
                dir.display()
            ));
        }
    }
    let askpass = cli().map_err(|e| e.to_string())?;
    let url = remote_url(&account.base_url, &request.repo).map_err(|e| e.to_string())?;
    let token = app.state::<Accounts>().token(&account)?;
    let user = push_username(account.kind, &account.login);
    let reference = crate::copies::reference_for(&account.base_url, &account.id, &request.repo);
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if let Some(job) = lock(shared).get_mut(index) {
        job.dest = Some(dir.clone());
    }
    tracing::info!(
        event = "clone_started",
        component = "clones",
        repo = %request.repo,
        borrowed = reference.is_some()
    );
    let progress = Arc::clone(shared);
    repo_clone::clone_with_progress(
        &url,
        &dir,
        reference.as_deref(),
        (&user, &token, &askpass),
        move |percent| {
            if let Some(job) = lock(&progress).get_mut(index) {
                job.percent = job.percent.max(percent);
            }
        },
    )
    .await
    .map_err(|e| e.to_string())
}

/// Queues clones of `repos`; a repo already queued, running or cloned is not queued again.
#[tauri::command]
pub fn clones_start(
    app: AppHandle,
    clones: State<'_, Clones>,
    repos: Vec<CloneRequest>,
) -> ClonesStatus {
    {
        let mut jobs = lock(&clones.0);
        for request in repos {
            let known = jobs.iter().any(|j| {
                j.request.account == request.account
                    && j.request.repo == request.repo
                    && matches!(
                        j.state,
                        JobState::Queued | JobState::Running | JobState::Done
                    )
            });
            if !known {
                jobs.push(Job {
                    request,
                    state: JobState::Queued,
                    percent: 0,
                    error: None,
                    abort: None,
                    dest: None,
                });
            }
        }
    }
    pump(&app);
    clones.status()
}

#[tauri::command]
pub fn clones_status(clones: State<'_, Clones>) -> ClonesStatus {
    clones.status()
}

/// Cancels the clone of one repo, or every unfinished one when `repo` is `None`.
#[tauri::command]
pub async fn clones_cancel(
    app: AppHandle,
    clones: State<'_, Clones>,
    account: Option<String>,
    repo: Option<String>,
) -> Result<ClonesStatus, CmdError> {
    let mut leftovers = Vec::new();
    {
        let mut jobs = lock(&clones.0);
        for job in jobs.iter_mut().filter(|j| {
            matches!(j.state, JobState::Queued | JobState::Running)
                && repo.as_ref().is_none_or(|r| {
                    *r == j.request.repo && account.as_ref().is_none_or(|a| *a == j.request.account)
                })
        }) {
            if let Some(task) = job.abort.take() {
                // Dropping the clone's future kills its git process (`kill_on_drop`).
                task.abort();
            }
            if job.state == JobState::Running {
                leftovers.extend(job.dest.take());
            }
            job.state = JobState::Cancelled;
            tracing::info!(event = "clone_cancelled", component = "clones", repo = %job.request.repo);
        }
    }
    if !leftovers.is_empty() {
        tauri::async_runtime::spawn_blocking(move || {
            for dir in leftovers {
                // git may still be writing for a moment after the kill.
                for _ in 0..10 {
                    if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            }
        })
        .await
        .map_err(|e| CmdError::Store(e.to_string()))?;
    }
    // A cancelled clone frees its slot for the next queued one.
    pump(&app);
    Ok(clones.status())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_total_weighs_each_clone_by_its_size() {
        use JobState::{Cancelled, Done, Queued, Running};
        assert_eq!(total(&[]), 100);
        // A large repo half done outweighs a small one done.
        assert_eq!(
            total(&[(Some(900), Running, 50), (Some(100), Done, 100)]),
            55
        );
        // Unknown sizes weigh like the average of the known ones; cancelled ones drop out.
        assert_eq!(
            total(&[
                (None, Queued, 0),
                (Some(100), Done, 100),
                (Some(5), Cancelled, 0)
            ]),
            50
        );
        assert_eq!(total(&[(None, Running, 40), (None, Running, 60)]), 50);
    }
}
