//! The built-in automation `context-optimization` and the files it hands between the dispatcher
//! and the session (#2241).
//!
//! The dispatcher's precheck picks one due repository, reads its context files from the forge
//! and writes them with the waiting notes as the [`Target`] (`context-optimization-target.json`
//! in the state folder). The session reads it through `gitoodo context optimize input` and hands
//! its answer in with `submit`, which checks it ([`super::plan::plan`]) and writes the
//! [`Outcome`] (`context-optimization-result.json`). The dispatcher then commits the files on a
//! new branch and opens the pull request; Gitoodo never merges it.

use super::notes::Note;
use super::plan::{self, Plan, Response, SourceFile};
use super::runs::Due;
use crate::automations::prompt::{AutomationsConfig, JobConfig, Precheck};
use crate::automations::schedule::{CronExpr, Schedule};
use crate::memory::{MemoryError, Store};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The job's id in the job file.
pub const JOB_ID: &str = "context-optimization";
/// Daily at 04:30 local time; each repository is still optimised at most weekly
/// ([`super::runs::MIN_DAYS`]).
pub const JOB_CRON: &str = "30 4 * * *";
/// Marker in the state folder: the job was added once; a person who removes it keeps it removed.
pub const JOB_MARKER: &str = "context-optimization-job.json";
/// The repositories a person asked a run for (`[{"account", "repo"}]`), in the state folder.
pub const REQUEST_FILE: &str = "context-optimization-requested.json";
/// The repository the running session optimises, in the state folder.
pub const TARGET_FILE: &str = "context-optimization-target.json";
/// The checked answer the dispatcher publishes, in the state folder.
pub const RESULT_FILE: &str = "context-optimization-result.json";

/// The job as it is added to the job file.
#[must_use]
pub fn job() -> JobConfig {
    JobConfig {
        id: JOB_ID.to_owned(),
        enabled: true,
        schedule: CronExpr::try_from(JOB_CRON.to_owned()).map_or(
            Schedule::Interval {
                every_minutes: 24 * 60,
                window: None,
            },
            |expr| Schedule::Cron { expr },
        ),
        precheck: Precheck::ContextOptimization,
        prompt: plan::PROMPT.to_owned(),
        directory: "~".to_owned(),
    }
}

/// Adds the job once per installation (see `memory::optimize::ensure_job`). Returns whether the
/// job was added.
///
/// # Errors
/// The job file is broken or cannot be written, or the marker cannot be written.
pub fn ensure_job(config_dir: &Path, state_dir: &Path) -> Result<bool, String> {
    let marker = state_dir.join(JOB_MARKER);
    if marker.exists() {
        return Ok(false);
    }
    let added = add_job(config_dir)?;
    std::fs::create_dir_all(state_dir)
        .and_then(|()| std::fs::write(&marker, br#"{"added":true}"#))
        .map_err(|e| format!("{JOB_MARKER}: {e}"))?;
    Ok(added)
}

fn add_job(config_dir: &Path) -> Result<bool, String> {
    let mut config = AutomationsConfig::load(config_dir).map_err(|e| e.to_string())?;
    if config.find(JOB_ID).is_some() {
        return Ok(false);
    }
    config.jobs.push(job());
    config.save(config_dir).map_err(|e| e.to_string())?;
    Ok(true)
}

/// A repository a person asked a run for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requested {
    pub account: String,
    pub repo: String,
}

/// The repositories a person asked a run for.
#[must_use]
pub fn requests(state_dir: &Path) -> Vec<Requested> {
    std::fs::read(state_dir.join(REQUEST_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Whether a person asked a run of `repo` of `account`.
#[must_use]
pub fn requested(state_dir: &Path, account: &str, repo: &str) -> bool {
    requests(state_dir)
        .iter()
        .any(|r| r.account == account && r.repo.eq_ignore_ascii_case(repo))
}

fn write_requests(state_dir: &Path, list: &[Requested]) -> Result<(), String> {
    let path = state_dir.join(REQUEST_FILE);
    if list.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{REQUEST_FILE}: {e}"))
            }
            _ => Ok(()),
        };
    }
    let json = serde_json::to_vec(list).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(state_dir)
        .and_then(|()| std::fs::write(&path, json))
        .map_err(|e| format!("{REQUEST_FILE}: {e}"))
}

/// A run on request (`gitoodo context optimize request`, the repository settings): the job is
/// added when it is missing, the next precheck takes this repository even when it had a run this
/// week or nothing changed, through the usage gate like a due run. The repository's switch and an
/// open context pull request still hold.
///
/// # Errors
/// The job is switched off, the job file is broken, or a file cannot be written.
pub fn request(
    config_dir: &Path,
    state_dir: &Path,
    account: &str,
    repo: &str,
) -> Result<(), String> {
    add_job(config_dir)?;
    let config = AutomationsConfig::load(config_dir).map_err(|e| e.to_string())?;
    if !config.find(JOB_ID).is_some_and(|j| j.enabled) {
        return Err(format!(
            "the automation {JOB_ID} is switched off; switch it on in Settings → Automations"
        ));
    }
    let mut list = requests(state_dir);
    if !list
        .iter()
        .any(|r| r.account == account && r.repo.eq_ignore_ascii_case(repo))
    {
        list.push(Requested {
            account: account.to_owned(),
            repo: repo.to_owned(),
        });
    }
    write_requests(state_dir, &list)?;
    crate::automations::overview::request_run_now(state_dir, JOB_ID)
        .map_err(|e| format!("run now: {e}"))
}

/// The requested run of `repo` of `account` happened (or cannot happen).
///
/// # Errors
/// The file cannot be written.
pub fn clear_request(state_dir: &Path, account: &str, repo: &str) -> Result<(), String> {
    let mut list = requests(state_dir);
    list.retain(|r| !(r.account == account && r.repo.eq_ignore_ascii_case(repo)));
    write_requests(state_dir, &list)
}

/// The repository a session optimises: its context files as on the base branch and the notes
/// waiting when the run started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub account: String,
    pub repo: String,
    /// The default branch and its head commit when the files were read.
    pub base: String,
    pub base_commit: String,
    /// The forge language: the pull request's and the reasons' language.
    pub language: crate::forge_language::Locale,
    pub files: Vec<SourceFile>,
    /// The waiting notes' ids.
    pub notes: Vec<i64>,
    /// Why the run started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<serde_json::Value>,
    /// The working copy on this computer the local files of `files` are in (#2545).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_copy: Option<std::path::PathBuf>,
    /// The files of `files` git ignores in the working copy: their changes become proposals
    /// ([`super::proposals`]), never part of a pull request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local: Vec<String>,
}

impl Target {
    /// Records why the run started.
    #[must_use]
    pub fn because(mut self, due: Due) -> Self {
        self.why = serde_json::to_value(due).ok();
        self
    }
}

/// The checked answer for one target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub target: Target,
    pub plan: Plan,
    /// Times publishing failed so far.
    #[serde(default)]
    pub attempts: u32,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The target of the running session, if any.
///
/// # Errors
/// The file cannot be read or is broken.
pub fn target(state_dir: &Path) -> Result<Option<Target>, String> {
    read_json(&state_dir.join(TARGET_FILE))
}

/// Writes the target of the next session.
///
/// # Errors
/// The file cannot be written.
pub fn write_target(state_dir: &Path, target: &Target) -> Result<(), String> {
    write_json(&state_dir.join(TARGET_FILE), target)
}

/// The checked answer waiting to be published, if any.
///
/// # Errors
/// The file cannot be read or is broken.
pub fn outcome(state_dir: &Path) -> Result<Option<Outcome>, String> {
    read_json(&state_dir.join(RESULT_FILE))
}

/// Writes the checked answer (again, with a counted failed attempt).
///
/// # Errors
/// The file cannot be written.
pub fn write_outcome(state_dir: &Path, outcome: &Outcome) -> Result<(), String> {
    write_json(&state_dir.join(RESULT_FILE), outcome)
}

/// The answer was published or given up: the files go.
pub fn clear_outcome(state_dir: &Path) {
    let _ = std::fs::remove_file(state_dir.join(RESULT_FILE));
    let _ = std::fs::remove_file(state_dir.join(TARGET_FILE));
}

/// The waiting notes the target names, as they are now (a note another run took meanwhile is
/// left out).
///
/// # Errors
/// The read fails.
pub fn target_notes(store: &Store, target: &Target) -> Result<Vec<Note>, MemoryError> {
    Ok(store
        .notes(&target.account, &target.repo, true)?
        .into_iter()
        .filter(|n| target.notes.contains(&n.id))
        .collect())
}

/// What `gitoodo context optimize input` prints for the running session.
///
/// # Errors
/// No session is running (no target), or a read fails.
pub fn input(store: &Store, state_dir: &Path) -> Result<plan::Input, String> {
    let target = target(state_dir)?.ok_or_else(no_target)?;
    let notes = target_notes(store, &target).map_err(|e| e.to_string())?;
    Ok(plan::input(
        &target.repo,
        target.language.english_name(),
        &target.files,
        notes,
    ))
}

fn no_target() -> String {
    format!(
        "no context optimisation is running ({TARGET_FILE} is missing); the automation \
         {JOB_ID} starts one"
    )
}

/// Checks the session's answer against the target; with `write` it is stored for the dispatcher,
/// which opens the pull request on its next pass.
///
/// # Errors
/// No session is running, the answer cannot be read, or a file cannot be written.
pub fn submit(
    store: &Store,
    state_dir: &Path,
    response: &Response,
    write: bool,
) -> Result<Plan, String> {
    let target = target(state_dir)?.ok_or_else(no_target)?;
    let notes = target_notes(store, &target).map_err(|e| e.to_string())?;
    let checked = plan::plan(&target.files, &notes, response);
    if write {
        write_outcome(
            state_dir,
            &Outcome {
                target: target.clone(),
                plan: checked.clone(),
                attempts: 0,
            },
        )?;
        clear_request(state_dir, &target.account, &target.repo)?;
    }
    Ok(checked)
}
