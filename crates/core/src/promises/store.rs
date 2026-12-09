//! What Gitoodo keeps of the promises' checks (#2349), in `promises.json` in the state folder:
//! per repository the commit each promise was last green on, and per pull request the checks its
//! last delivery reported (the merge step reads them, [`super::merge_hold`]). No token, no output
//! of a check: only names, commands, results and commits.

use super::{Outcome, Report};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "promises.json";
/// The most pull requests kept per repository; the oldest go first.
const MAX_PULLS: usize = 100;

/// The commit a promise's check last passed on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Green {
    pub commit: String,
    /// Unix seconds of the delivery that reported it.
    pub at: i64,
    /// The pull request it was reported for.
    pub pull: u64,
}

/// The checks the last delivery of one pull request reported.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pull {
    pub at: i64,
    pub report: Report,
    /// The last time a worker was sent back to run checks for it (#3002).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    /// The head commit a person let merge although its promise checks are open (#3003); a new
    /// commit is checked afresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waived: Option<String>,
    /// The head commit a person asked to run the checks for again (#3003), until the dispatcher
    /// took the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerun: Option<String>,
}

/// A worker sent back for the checks of one head commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub head: String,
    /// What the worker was told ([`super::order_section`]).
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct RepoRecord {
    #[serde(default)]
    green: BTreeMap<String, Green>,
    #[serde(default)]
    pulls: BTreeMap<u64, Pull>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    /// `account/owner/name` → its record.
    #[serde(default)]
    repos: BTreeMap<String, RepoRecord>,
}

fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

fn load(state_dir: &Path) -> File {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(state_dir: &Path, file: &File) -> bool {
    let result = serde_json::to_vec_pretty(file)
        .map_err(std::io::Error::other)
        .and_then(|bytes| {
            crate::store::fsutil::write_atomic(&path_in(state_dir), &bytes)
                .map_err(std::io::Error::other)
        });
    if let Err(err) = &result {
        tracing::warn!(event = "promises.not_written", error = %err, "promise checks not recorded");
    }
    result.is_ok()
}

/// The record key of `repo` (`owner/name`) of `account`.
#[must_use]
pub fn key(account: &str, repo: &str) -> String {
    format!("{account}/{repo}")
}

/// Keeps `report` as the checks of pull request `pull` of the repository `key` ([`key`]): a
/// run replaces the earlier one of the same promise, a report on another commit drops the runs
/// of the earlier commit, and every passed run makes its commit the
/// promise's last green one.
pub fn record(state_dir: &Path, key: &str, pull: u64, report: &Report, now: i64) {
    if report.runs.is_empty() {
        return;
    }
    let mut file = load(state_dir);
    let record = file.repos.entry(key.to_owned()).or_default();
    let entry = record.pulls.entry(pull).or_default();
    entry.at = now;
    if entry.report.commit != report.commit {
        // Runs on an older commit say nothing about the new one.
        entry.report.runs.clear();
    }
    entry.report.commit.clone_from(&report.commit);
    for run in &report.runs {
        entry.report.runs.retain(|r| r.promise != run.promise);
        entry.report.runs.push(run.clone());
        if run.outcome == Outcome::Passed && !report.commit.is_empty() {
            record.green.insert(
                run.promise.clone(),
                Green {
                    commit: report.commit.clone(),
                    at: now,
                    pull,
                },
            );
        }
    }
    while record.pulls.len() > MAX_PULLS {
        let Some(oldest) = record
            .pulls
            .iter()
            .min_by_key(|(_, p)| p.at)
            .map(|(n, _)| *n)
        else {
            break;
        };
        record.pulls.remove(&oldest);
    }
    save(state_dir, &file);
}

/// Moves the checks reported for pull request `pull` of the repository `key` from commit `from`
/// to `to`, the head Gitoodo made itself by bringing the base branch into the branch (#2349):
/// the worker's content is unchanged, so its checks still speak for it. Nothing moves when the
/// report is for another commit than `from` (commits pushed after the delivery stay unchecked);
/// the last green commits stay where the checks ran. `true` when the report moved.
pub fn carry(state_dir: &Path, key: &str, pull: u64, from: &str, to: &str) -> bool {
    let mut file = load(state_dir);
    let Some(entry) = file.repos.get_mut(key).and_then(|r| r.pulls.get_mut(&pull)) else {
        return false;
    };
    if to.is_empty() || !super::same_commit(&entry.report.commit, from) {
        return false;
    }
    entry.report.commit = to.to_owned();
    save(state_dir, &file);
    true
}

/// Keeps that a worker is sent back for pull request `pull` of the repository `key` with `order`.
/// `false` when one was sent for that head before, or it cannot be written: then nobody is sent,
/// so a head never gets a second run, also after a restart of the service.
pub fn send(state_dir: &Path, key: &str, pull: u64, order: Order, now: i64) -> bool {
    let mut file = load(state_dir);
    let record = file.repos.entry(key.to_owned()).or_default();
    let entry = record.pulls.entry(pull).or_default();
    if entry
        .order
        .as_ref()
        .is_some_and(|o| super::same_commit(&o.head, &order.head))
    {
        return false;
    }
    entry.at = now;
    entry.order = Some(order);
    save(state_dir, &file)
}

/// "Merge anyway" on the card (#3003): lets pull request `pull` of the repository `key` merge on
/// `head` alone, whatever its promise checks say. `false` when `head` is empty or the
/// record cannot be written.
pub fn waive(state_dir: &Path, key: &str, pull: u64, head: &str) -> bool {
    if head.is_empty() {
        return false;
    }
    let mut file = load(state_dir);
    let entry = file
        .repos
        .entry(key.to_owned())
        .or_default()
        .pulls
        .entry(pull)
        .or_default();
    entry.waived = Some(head.to_owned());
    save(state_dir, &file)
}

/// Whether a person let pull request `pull` of the repository `key` merge on `head`.
#[must_use]
pub fn waived(state_dir: &Path, key: &str, pull: u64, head: &str) -> bool {
    self::pull(state_dir, key, pull)
        .and_then(|p| p.waived)
        .is_some_and(|w| super::same_commit(&w, head))
}

/// "Run the check" on the card (#3003): asks the dispatcher to send a worker back for `head`
/// again, although one was sent for it before. `false` when `head` is empty or the record cannot
/// be written.
pub fn ask_rerun(state_dir: &Path, key: &str, pull: u64, head: &str) -> bool {
    if head.is_empty() {
        return false;
    }
    let mut file = load(state_dir);
    let entry = file
        .repos
        .entry(key.to_owned())
        .or_default()
        .pulls
        .entry(pull)
        .or_default();
    entry.rerun = Some(head.to_owned());
    save(state_dir, &file)
}

/// Takes the request of [`ask_rerun`] for `head`: it ends, and the earlier order for that head
/// goes, so [`send`] takes one again. `false` when nobody asked for that head.
pub fn take_rerun(state_dir: &Path, key: &str, pull: u64, head: &str) -> bool {
    let mut file = load(state_dir);
    let Some(entry) = file.repos.get_mut(key).and_then(|r| r.pulls.get_mut(&pull)) else {
        return false;
    };
    if !entry
        .rerun
        .as_ref()
        .is_some_and(|h| super::same_commit(h, head))
    {
        return false;
    }
    entry.rerun = None;
    if entry
        .order
        .as_ref()
        .is_some_and(|o| super::same_commit(&o.head, head))
    {
        entry.order = None;
    }
    save(state_dir, &file)
}

/// The order for `head` among the pull requests of the repository `key`.
#[must_use]
pub fn order_for(state_dir: &Path, key: &str, head: &str) -> Option<Order> {
    load(state_dir)
        .repos
        .remove(key)?
        .pulls
        .into_values()
        .filter_map(|p| p.order)
        .find(|o| super::same_commit(&o.head, head))
}

/// The checks reported for pull request `pull` of the repository `key`; none when there are none.
#[must_use]
pub fn pull(state_dir: &Path, key: &str, pull: u64) -> Option<Pull> {
    load(state_dir)
        .repos
        .remove(key)
        .and_then(|mut r| r.pulls.remove(&pull))
}

/// The last green commit of every promise of the repository `key`, by its sentence.
#[must_use]
pub fn green(state_dir: &Path, key: &str) -> BTreeMap<String, Green> {
    load(state_dir)
        .repos
        .remove(key)
        .map(|r| r.green)
        .unwrap_or_default()
}
