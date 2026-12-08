//! The files issue branches change, for the classifier's overlap wait (#1576,
//! `gitoodo_core::orchestration::dispatch::overlap`), written to the state folder the classifier
//! reads before each start:
//!
//! - **Working copies here:** the running issues' branches and the earlier branches of the
//!   first ready issues, read with git at once, without a fetch.
//! - **Forge:** a branch without a working copy here (a run on a worker machine, an earlier
//!   branch pushed elsewhere) is compared with the base on the forge (`changed_files`), once its
//!   branch exists. Bounded: per repository at most every [`FORGE_EVERY`], for at most
//!   [`FORGE_BRANCHES`] branches, in the background (the start never waits for it), and a
//!   branch whose head did not move is not compared again.
//!
//! Every write is a locked read-modify-write (`BranchFiles::update`), so starts of several
//! repositories and the forge reads never drop each other's records.

use super::{Dispatcher, home};
use gitoodo_core::orchestration::Target;
use gitoodo_core::orchestration::config::{Config, Rule};
use gitoodo_core::orchestration::dispatch::lease::issue_key;
use gitoodo_core::orchestration::dispatch::{overlap, worktree};
use gitoodo_core::orchestration::read_model::{ReadModel, Readiness};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often one repository's branches are read from the forge at most.
const FORGE_EVERY: Duration = Duration::from_secs(5 * 60);
/// How many branches one forge read looks at at most (running ones first).
const FORGE_BRANCHES: usize = 12;
/// How many of the first ready issues have their earlier branch looked at.
const READY_LOOKED_AT: usize = 8;
/// How long one forge read may take before it is given up.
const FORGE_TIMEOUT: Duration = Duration::from_secs(60);

/// When each repository's branches were last read from the forge, by `account/repo`.
static FORGE_READ: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());

/// A branch to read: its issue and the name its current title gives (the forge read finds it by
/// its number, `overlap::branch_for`; the name is only asked where the forge lists none).
struct Wanted {
    number: u64,
    branch: String,
}

impl Dispatcher {
    /// Records the files the branches of `repo`'s running issues and the earlier branches of its
    /// first ready issues change. Errors only leave the record as it was: unknown never blocks.
    pub(super) async fn record_branch_files(
        &self,
        config: &Config,
        model: &ReadModel,
        account: &str,
        repo: &str,
    ) {
        if !config.rule_on(account, repo, Rule::OverlapWait) {
            return;
        }
        let Some(model_repo) = model
            .repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
        else {
            return;
        };
        let running = model_repo.issues.iter().filter(|i| {
            matches!(i.readiness, Readiness::InProgress | Readiness::InReview) || i.pull.is_some()
        });
        let ready = model_repo
            .issues
            .iter()
            .filter(|i| i.readiness == Readiness::Ready && i.lease.is_none())
            .take(READY_LOOKED_AT);
        let d = &config.dispatch;
        let wanted: Vec<Wanted> = running
            .chain(ready)
            .map(|i| Wanted {
                number: i.number,
                branch: worktree::branch_name(&d.branch_prefix, i.number, &i.title),
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        let dir = self.state_dir.clone();
        let root = worktree::expand_home(&d.worktree_root, &home());
        let base = self.target_base(config, account, repo).await;
        if base.is_empty() {
            // No target branch known: nothing to compare the branches with.
            return;
        }
        let (owned_account, owned_repo) = (account.to_owned(), repo.to_owned());
        let local_base = base.clone();
        let local = tokio::task::spawn_blocking(move || {
            record_local(
                &dir,
                &root,
                &local_base,
                &owned_account,
                &owned_repo,
                wanted,
            )
        })
        .await
        .unwrap_or_default();
        if local.is_empty() || !forge_due(account, repo) {
            return;
        }
        match self.target_for(config, account, repo).await {
            Ok(target) => {
                let dir = self.state_dir.clone();
                let refs = (base.clone(), d.branch_prefix.clone());
                let account = account.to_owned();
                tokio::spawn(async move {
                    let read = tokio::time::timeout(
                        FORGE_TIMEOUT,
                        record_forge(&dir, &target, &account, &refs, local),
                    );
                    if read.await.is_err() {
                        tracing::warn!(event = "dispatch.overlap_forge_error", repo = %target.repo.full_name, error = "timeout", "branch files not read from the forge");
                    }
                });
            }
            Err(err) => {
                tracing::warn!(event = "dispatch.overlap_forge_error", repo = %repo, error = %err, "branch files not read from the forge");
            }
        }
    }
}

/// Reads the branches of `wanted` that have a working copy here and records them; returns the
/// others, for the forge.
fn record_local(
    dir: &Path,
    root: &Path,
    base: &str,
    account: &str,
    repo: &str,
    wanted: Vec<Wanted>,
) -> Vec<Wanted> {
    let mut read = Vec::new();
    let mut elsewhere = Vec::new();
    for w in wanted {
        let path: PathBuf = worktree::worktree_path(root, repo, w.number);
        match overlap::branch_files(&path, base) {
            Some(files) => read.push((w.number, files)),
            None if !path.exists() => elsewhere.push(w),
            None => {}
        }
    }
    if !read.is_empty() {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let saved = overlap::BranchFiles::update(dir, |record| {
            for (n, files) in read {
                record.record(&issue_key(account, repo, n), files, now);
            }
        });
        if let Err(err) = saved {
            tracing::warn!(event = "dispatch.overlap_record_error", error = %err, "branch files not recorded");
        }
    }
    elsewhere
}

/// Whether `account/repo`'s branches may be read from the forge now; marks the read.
fn forge_due(account: &str, repo: &str) -> bool {
    let mut last = FORGE_READ.lock().unwrap_or_else(PoisonError::into_inner);
    let key = format!("{account}/{repo}");
    let now = Instant::now();
    if last
        .get(&key)
        .is_some_and(|at| now.duration_since(*at) < FORGE_EVERY)
    {
        return false;
    }
    last.insert(key, now);
    true
}

/// Compares the branches of `wanted` that exist on the forge with the base and records what
/// they change; a branch whose head did not move since the last read keeps its record.
async fn record_forge(
    dir: &Path,
    target: &Target,
    account: &str,
    (base, prefix): &(String, String),
    wanted: Vec<Wanted>,
) {
    let repo = &target.repo;
    let wanted: Vec<overlap::ForgeWanted> = wanted
        .into_iter()
        .map(|w| overlap::ForgeWanted {
            key: issue_key(account, &repo.full_name, w.number),
            number: w.number,
            by_title: w.branch,
        })
        .collect();
    let known = overlap::BranchFiles::load(dir);
    let read = overlap::read_forge(
        target.adapter.as_ref(),
        repo,
        (base, prefix),
        &wanted,
        &known,
        FORGE_BRANCHES,
    )
    .await;
    let read = match read {
        Ok(read) if !read.is_empty() => read,
        Ok(_) => return,
        Err(err) => {
            tracing::warn!(event = "dispatch.overlap_forge_error", repo = %repo.full_name, error = %err, "branch files not read from the forge");
            return;
        }
    };
    let dir = dir.to_path_buf();
    let saved = tokio::task::spawn_blocking(move || {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        overlap::BranchFiles::update(&dir, |record| {
            for (key, files, head) in read {
                record.record_head(&key, files, Some(head), now);
            }
        })
    })
    .await;
    if let Ok(Err(err)) = saved {
        tracing::warn!(event = "dispatch.overlap_record_error", error = %err, "branch files not recorded");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forge_is_read_at_most_every_few_minutes_per_repository() {
        assert!(forge_due("a", "o/overlap-test"));
        assert!(!forge_due("a", "o/overlap-test"));
        assert!(forge_due("a", "o/overlap-other"));
    }
}
