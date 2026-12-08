//! One pass of the context optimisation as the dispatcher runs it (#2241): the precheck that
//! follows open runs, measures the repositories and picks the one that is due, and the
//! publication of a checked answer. The dispatcher supplies one forge adapter per repository
//! (the account's token stays in the dispatcher); everything else is here so it can be tested
//! with a fake forge.

use super::forge::{self, Snapshot};
use super::job::{self, Outcome, Target};
use super::merges::{self, Merge};
use super::plan::{Plan, SourceFile};
use super::proposals::{self, Proposal};
use super::runs::{self, Due, Facts, NotDue, RunState};
use crate::forge::ForgeAdapter;
use crate::forge_language::Locale;
use crate::memory::Store;
use crate::model::Repo;
use std::path::Path;

/// Failed publications of one answer before it is given up (recorded as `failed`).
pub const MAX_ATTEMPTS: u32 = 3;

/// A repository the pass looks at: one whose state writes (paused or active).
pub struct Candidate<'a> {
    pub account: &'a str,
    pub repo: &'a str,
    /// The repository's switch (`RepoConfig::context_optimization`).
    pub enabled: bool,
    pub locale: Locale,
    /// `None` when the account has no token: the repository is skipped and named.
    pub adapter: Option<&'a dyn ForgeAdapter>,
    /// The repository's working copy on this computer, whose context files git ignores are
    /// curated by proposal (#2545); `None` when it has none.
    pub local: Option<&'a Path>,
    /// The repository's `integration_branch` setting: the context files are read from it
    /// (`None` follows the forge's default branch, #2713).
    pub integration: Option<&'a str>,
}

/// What the precheck found.
#[derive(Debug, Default)]
pub struct Checked {
    /// The repository a session optimises now (its target is written).
    pub target: Option<Target>,
    /// Repositories that could not be checked, with the reason (no token or secret in it).
    pub problems: Vec<String>,
    /// At least one repository failed a forge call (network, timeout, API error); transient
    /// failures trigger a scheduler retry rather than settling the run as `no_hit`.
    pub forge_failed: bool,
    /// Open runs whose pull request was merged or closed in this pass.
    pub settled: Vec<(String, RunState)>,
    /// Repositories whose duplicate local context files got a merge proposal in this pass
    /// (#2547), with the files, the source first.
    pub merges: Vec<(String, Vec<String>)>,
}

/// Keeps the merge proposals of the duplicate local context files of every repository with its
/// switch on and a working copy here up to date (#2547); needs no forge and no run.
fn propose_merges(
    checked: &mut Checked,
    state_dir: &Path,
    candidates: &[Candidate<'_>],
    now: jiff::Timestamp,
) {
    for candidate in candidates {
        let Some(copy) = candidate.local.filter(|_| candidate.enabled) else {
            continue;
        };
        let name = format!("{}/{}", candidate.account, candidate.repo);
        let waiting: Vec<String> = merges::for_repo(state_dir, candidate.account, candidate.repo)
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.id)
            .collect();
        match merges::propose(state_dir, (candidate.account, candidate.repo), copy, now) {
            Ok(Some(merge)) if !waiting.contains(&merge.id) => checked
                .merges
                .push((name, merge.files.into_iter().map(|f| f.name).collect())),
            Ok(_) => {}
            Err(e) => checked.problems.push(format!("{name}: {e}")),
        }
    }
}

async fn repo_of(adapter: &dyn ForgeAdapter, full_name: &str) -> Result<Repo, String> {
    adapter
        .list_repos()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|r| r.full_name.eq_ignore_ascii_case(full_name))
        .ok_or_else(|| format!("{full_name} is not among the account's repositories"))
}

/// Follows the open run of one repository; returns the new state when it settled.
async fn refresh(
    store: &mut Store,
    candidate: &Candidate<'_>,
    adapter: &dyn ForgeAdapter,
) -> Result<Option<RunState>, String> {
    let runs = store
        .context_runs(candidate.account, candidate.repo)
        .map_err(|e| e.to_string())?;
    let Some(open) = runs.iter().find(|r| r.state == RunState::Open) else {
        return Ok(None);
    };
    let Some(pull) = open.record.pull else {
        store
            .set_context_run_state(open.id, RunState::Failed)
            .map_err(|e| e.to_string())?;
        return Ok(Some(RunState::Failed));
    };
    let repo = repo_of(adapter, candidate.repo).await?;
    let state = forge::pull_run_state(adapter, &repo, pull)
        .await
        .map_err(|e| e.to_string())?;
    if state == RunState::Open {
        return Ok(None);
    }
    store
        .set_context_run_state(open.id, state)
        .map_err(|e| e.to_string())?;
    Ok(Some(state))
}

/// Reads and records a repository's context files.
///
/// # Errors
/// The forge refused a read or the size could not be stored.
pub async fn measure(
    store: &mut Store,
    key: (&str, &str),
    adapter: &dyn ForgeAdapter,
    integration: Option<&str>,
) -> Result<(Snapshot, runs::Size), String> {
    measure_with(store, key, adapter, integration, Vec::new()).await
}

/// [`measure`] with the local context files of the working copy (#2545): they join the files the
/// forge has (a file the forge has wins), and the `AGENTS.md` the forge would get created is
/// dropped, since the repository keeps its context locally.
async fn measure_with(
    store: &mut Store,
    (account, full_name): (&str, &str),
    adapter: &dyn ForgeAdapter,
    integration: Option<&str>,
    local: Vec<SourceFile>,
) -> Result<(Snapshot, runs::Size), String> {
    let repo = repo_of(adapter, full_name).await?;
    let mut snapshot = forge::snapshot(adapter, &repo, integration)
        .await
        .map_err(|e| e.to_string())?;
    let local: Vec<SourceFile> = local
        .into_iter()
        .filter(|l| {
            !snapshot
                .files
                .iter()
                .any(|f| f.path == l.path && f.content.is_some())
        })
        .collect();
    if !local.is_empty() {
        snapshot.files.retain(|f| f.content.is_some());
        snapshot.files.extend(local);
        snapshot
            .files
            .sort_by_key(|f| super::CONTEXT_FILES.iter().position(|n| *n == f.path));
    }
    let size = store
        .record_context_size((account, full_name), &snapshot.sizes())
        .map_err(|e| e.to_string())?;
    Ok((snapshot, size))
}

/// The precheck: a hit when one repository is due. Open runs are followed first; a repository
/// with an open run, a run this week (unless requested), its switch off or nothing new is left
/// alone. Of the due ones the repository whose last run is oldest wins; its target is written
/// for the session. Nothing starts while an answer waits to be published.
///
/// # Errors
/// The memory file cannot be read or the target cannot be written.
pub async fn precheck(
    store: &mut Store,
    state_dir: &Path,
    candidates: &[Candidate<'_>],
    now: jiff::Timestamp,
) -> Result<Checked, String> {
    let mut checked = Checked::default();
    propose_merges(&mut checked, state_dir, candidates, now);
    if job::outcome(state_dir)?.is_some() {
        return Ok(checked);
    }
    let mut best: Option<(Option<String>, Target)> = None;
    for candidate in candidates {
        let name = format!("{}/{}", candidate.account, candidate.repo);
        let Some(adapter) = candidate.adapter else {
            if candidate.enabled {
                checked
                    .problems
                    .push(format!("{name}: the account has no token"));
            }
            continue;
        };
        match refresh(store, candidate, adapter).await {
            Ok(Some(state)) => checked.settled.push((name.clone(), state)),
            Ok(None) => {}
            Err(e) => {
                checked.forge_failed = true;
                checked.problems.push(format!("{name}: {e}"));
                continue;
            }
        }
        let runs = store
            .context_runs(candidate.account, candidate.repo)
            .map_err(|e| e.to_string())?;
        let waiting = store
            .notes(candidate.account, candidate.repo, true)
            .map_err(|e| e.to_string())?;
        let requested = job::requested(state_dir, candidate.account, candidate.repo);
        let mut facts = Facts {
            enabled: candidate.enabled,
            runs: &runs,
            waiting_notes: waiting.len(),
            requested,
            size: None,
        };
        match runs::due(&facts, now) {
            Err(NotDue::Off | NotDue::OpenPull { .. } | NotDue::Recent) => {
                if requested && !candidate.enabled {
                    let _ = job::clear_request(state_dir, candidate.account, candidate.repo);
                }
                continue;
            }
            Ok(_) | Err(NotDue::Nothing) => {}
        }
        let local = candidate
            .local
            .map(proposals::local_files)
            .unwrap_or_default();
        let local_names: Vec<String> = local.iter().map(|f| f.path.clone()).collect();
        let (snapshot, size) = match measure_with(
            store,
            (candidate.account, candidate.repo),
            adapter,
            candidate.integration,
            local,
        )
        .await
        {
            Ok(found) => found,
            Err(e) => {
                checked.forge_failed = true;
                checked.problems.push(format!("{name}: {e}"));
                continue;
            }
        };
        // No file to curate and none it may create (ignored on purpose): nothing to do.
        if snapshot.files.is_empty() {
            continue;
        }
        facts.size = Some(&size);
        // The local files that made it in (a file the forge has wins).
        let local: Vec<String> = snapshot
            .files
            .iter()
            .filter(|f| f.sha.is_none() && f.content.is_some() && local_names.contains(&f.path))
            .map(|f| f.path.clone())
            .collect();
        let Ok(due) = runs::due(&facts, now) else {
            continue;
        };
        let last = runs
            .iter()
            .find(|r| r.state != RunState::Failed)
            .map(|r| r.at.clone());
        let target = Target {
            account: candidate.account.to_owned(),
            repo: candidate.repo.to_owned(),
            base: snapshot.base,
            base_commit: snapshot.base_commit,
            language: candidate.locale,
            files: snapshot.files,
            notes: waiting.iter().map(|n| n.id).collect(),
            why: None,
            local_copy: (!local.is_empty())
                .then(|| candidate.local.map(Path::to_path_buf))
                .flatten(),
            local,
        }
        .because(due);
        let better = match &best {
            None => true,
            // A request goes first; then the repository that waited longest (none yet first).
            Some((at, current)) => {
                let current_requested = current.why == serde_json::to_value(Due::Requested).ok();
                (due == Due::Requested && !current_requested)
                    || (due == Due::Requested) == current_requested && last < *at
            }
        };
        if better {
            best = Some((last, target));
        }
    }
    if let Some((_, target)) = best {
        job::write_target(state_dir, &target)?;
        checked.target = Some(target);
    }
    Ok(checked)
}

/// What publishing the waiting answer did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Published {
    /// No answer waits.
    Nothing,
    /// The pull request is open; `proposed` names the local files that got a proposal besides.
    Opened {
        repo: String,
        pull: u64,
        url: String,
        proposed: Vec<String>,
    },
    /// Only local context files changed: they got a proposal each, no pull request (#2545).
    Proposed { repo: String, files: Vec<String> },
    /// The answer changed no file: recorded as `empty`.
    Empty { repo: String },
    /// The answer changed no file but found contradictions: an issue asks a person to decide
    /// (recorded as `empty` with the issue's link).
    Reported { repo: String, url: String },
    /// Publishing failed; it is tried again on the next pass, `given_up` after [`MAX_ATTEMPTS`].
    Failed {
        repo: String,
        error: String,
        given_up: bool,
    },
}

/// Opens the issue that asks a person to decide the contradictions of `plan`; its link.
async fn report_conflicts(
    adapter: Option<&dyn ForgeAdapter>,
    target: &job::Target,
    plan: &crate::repo_context::plan::Plan,
) -> Result<String, String> {
    let adapter = adapter.ok_or("the account has no token")?;
    let repo = repo_of(adapter, &target.repo).await?;
    let (title, body) = forge::conflicts_issue_text(plan, target.language);
    let issue = adapter
        .create_issue(
            &repo,
            &crate::model::NewIssue {
                title,
                body,
                labels: Vec::new(),
                assignees: Vec::new(),
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(issue.html_url)
}

/// The part of `plan` the forge may see: without the files of `local`, their changes and the
/// contradictions that quote them, so nothing a repository keeps locally reaches a pull request
/// or an issue (#2545).
fn forge_part(plan: &Plan, local: &[String]) -> Plan {
    let is_local = |path: &str| local.iter().any(|l| l == path);
    let files: Vec<_> = plan
        .files
        .iter()
        .filter(|f| !is_local(&f.path))
        .cloned()
        .collect();
    let changes: Vec<_> = plan
        .changes
        .iter()
        .filter(|c| !is_local(&c.file))
        .cloned()
        .collect();
    let notes_taken = plan
        .notes_taken
        .iter()
        .copied()
        .filter(|n| changes.iter().any(|c| c.notes.contains(n)))
        .collect();
    Plan {
        tokens_before: files.iter().map(|f| f.tokens_before).sum(),
        tokens_after: files.iter().map(|f| f.tokens_after).sum(),
        conflicts: plan
            .conflicts
            .iter()
            .filter(|c| !c.items.iter().any(|i| is_local(&i.file)))
            .cloned()
            .collect(),
        skipped: plan.skipped.clone(),
        notes_skipped: plan.notes_skipped.clone(),
        files,
        changes,
        notes_taken,
    }
}

/// Leaves a proposal for every changed local file of `outcome` (#2545); their names.
fn propose_local(state_dir: &Path, outcome: &Outcome, stamp: i64) -> Result<Vec<String>, String> {
    let target = &outcome.target;
    let changed: Vec<_> = outcome
        .plan
        .files
        .iter()
        .filter(|f| f.changed && target.local.contains(&f.path))
        .collect();
    if changed.is_empty() {
        return Ok(Vec::new());
    }
    let copy = target
        .local_copy
        .as_deref()
        .ok_or("the working copy of the local context files is unknown")?;
    let at = jiff::Timestamp::from_second(stamp)
        .unwrap_or_else(|_| jiff::Timestamp::now())
        .to_string();
    let mut names = Vec::new();
    for file in changed {
        let before = target
            .files
            .iter()
            .find(|f| f.path == file.path)
            .and_then(|f| f.content.clone())
            .unwrap_or_default();
        proposals::propose(
            state_dir,
            Proposal {
                id: String::new(),
                account: target.account.clone(),
                repo: target.repo.clone(),
                file: file.path.clone(),
                path: copy.join(&file.path),
                before,
                after: file.content.clone(),
                at: at.clone(),
                tokens_before: file.tokens_before,
                tokens_after: file.tokens_after,
                changes: outcome
                    .plan
                    .changes
                    .iter()
                    .filter(|c| c.file == file.path)
                    .cloned()
                    .collect(),
            },
            stamp,
        )?;
        names.push(file.path.clone());
    }
    Ok(names)
}

/// Publishes the waiting answer, if any: changes of local context files become proposals
/// ([`proposals`], #2545), the files the repository has are committed and their pull request
/// opened, and the run is recorded. `adapter_for` gives the forge of the target's account.
///
/// # Errors
/// The memory file or the answer file cannot be read or written.
pub async fn publish(
    store: &mut Store,
    state_dir: &Path,
    adapter: Option<&dyn ForgeAdapter>,
    stamp: i64,
) -> Result<Published, String> {
    let Some(mut outcome) = job::outcome(state_dir)? else {
        return Ok(Published::Nothing);
    };
    let target = outcome.target.clone();
    let name = format!("{}/{}", target.account, target.repo);
    let key = (target.account.as_str(), target.repo.as_str());
    let notes = job::target_notes(store, &target).map_err(|e| e.to_string())?;
    let shared = forge_part(&outcome.plan, &target.local);
    let result = match propose_local(state_dir, &outcome, stamp) {
        Err(e) => Err(e),
        Ok(proposed) if !shared.changes_files() => {
            let mut record = forge::record_of(&outcome.plan);
            let reported = if shared.conflicts.is_empty() {
                None
            } else {
                match report_conflicts(adapter, &target, &shared).await {
                    Ok(url) => {
                        record.url = Some(url.clone());
                        Some(url)
                    }
                    Err(e) => {
                        record.error = Some(e);
                        None
                    }
                }
            };
            let state = if proposed.is_empty() {
                RunState::Empty
            } else {
                RunState::Proposed
            };
            store
                .record_context_run(key, state, &record)
                .map_err(|e| e.to_string())?;
            job::clear_outcome(state_dir);
            return Ok(match (reported, proposed.is_empty()) {
                (_, false) => Published::Proposed {
                    repo: name,
                    files: proposed,
                },
                (Some(url), true) => Published::Reported { repo: name, url },
                (None, true) => Published::Empty { repo: name },
            });
        }
        Ok(proposed) => match adapter {
            None => Err("the account has no token".to_owned()),
            Some(adapter) => match repo_of(adapter, &target.repo).await {
                Err(e) => Err(e),
                Ok(repo) => forge::publish(
                    adapter,
                    &repo,
                    (&target.base, &target.base_commit),
                    &shared,
                    &notes,
                    target.language,
                    stamp,
                )
                .await
                .map(|record| (record, proposed))
                .map_err(|e| e.to_string()),
            },
        },
    };
    match result {
        Ok((record, proposed)) => {
            let pull = record.pull.unwrap_or_default();
            let url = record.url.clone().unwrap_or_default();
            let record = runs::RunRecord {
                pull: record.pull,
                url: record.url,
                branch: record.branch,
                ..forge::record_of(&outcome.plan)
            };
            store
                .record_context_run(key, RunState::Open, &record)
                .map_err(|e| e.to_string())?;
            job::clear_outcome(state_dir);
            Ok(Published::Opened {
                repo: name,
                pull,
                url,
                proposed,
            })
        }
        Err(error) => {
            outcome.attempts += 1;
            let given_up = outcome.attempts >= MAX_ATTEMPTS;
            if given_up {
                let record = runs::RunRecord {
                    error: Some(error.clone()),
                    ..forge::record_of(&outcome.plan)
                };
                store
                    .record_context_run(key, RunState::Failed, &record)
                    .map_err(|e| e.to_string())?;
                job::clear_outcome(state_dir);
            } else {
                job::write_outcome(state_dir, &Outcome { ..outcome })?;
            }
            Ok(Published::Failed {
                repo: name,
                error,
                given_up,
            })
        }
    }
}

/// What the repository settings show of one repository's context (#2241).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct View {
    /// The repository's switch.
    pub enabled: bool,
    /// The last measured context files, `None` before the first measurement.
    pub size: Option<runs::Size>,
    pub waiting_notes: usize,
    /// The newest run.
    pub last_run: Option<runs::Run>,
    /// A person asked for a run that has not started yet.
    pub requested: bool,
    /// The proposed changes of the repository's local context files waiting for a person
    /// (#2545, #2546), oldest first.
    pub proposals: Vec<Proposal>,
    /// The proposals to merge the repository's duplicate local context files (#2547).
    pub merges: Vec<Merge>,
    /// Why the live measurement failed, when one was asked for (no secret in it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The view of `repo` of `account`; with `adapter` its context files are measured first.
///
/// # Errors
/// The memory file cannot be read.
pub async fn view(
    store: &mut Store,
    state_dir: &Path,
    (account, repo): (&str, &str),
    enabled: bool,
    adapter: Option<&dyn ForgeAdapter>,
    integration: Option<&str>,
) -> Result<View, String> {
    let error = match adapter {
        Some(adapter) => measure(store, (account, repo), adapter, integration)
            .await
            .err(),
        None => None,
    };
    Ok(View {
        enabled,
        size: store
            .context_size(account, repo)
            .map_err(|e| e.to_string())?,
        waiting_notes: store
            .notes(account, repo, true)
            .map_err(|e| e.to_string())?
            .len(),
        last_run: store
            .context_runs(account, repo)
            .map_err(|e| e.to_string())?
            .into_iter()
            .next(),
        requested: job::requested(state_dir, account, repo),
        proposals: proposals::for_repo(state_dir, account, repo)?,
        merges: merges::for_repo(state_dir, account, repo)?,
        error,
    })
}

#[cfg(test)]
mod tests;
