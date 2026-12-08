//! Status and label changes from the Leitstand (#201).
//!
//! A status change sets the label that stands for the new status (the account's mapping first,
//! otherwise the standard label) and removes every label that stands for another status, so the
//! issue resolves to exactly the chosen status afterwards (see [`crate::status::resolve_status`]).
//! Other labels are added or removed by name. All calls need the same token permission as
//! commenting ([`crate::forge::scopes::ScopeFeature::Answer`]); a missing one comes back as
//! [`SnapshotError::MissingScope`].

use serde::{Deserialize, Serialize};

use crate::answer::{AnswerError, find_repo};
use crate::forge::maintenance::LabelSpec;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{IssueKind, Repo};
use crate::orchestration::catalog;
use crate::orchestration::config::Profile;
use crate::status::{Status, StatusMapping};
use crate::sync::questions::SnapshotError;

/// Labels to add to and remove from one issue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelChange {
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

impl LabelChange {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }

    /// Trims names, drops blanks and case-insensitive duplicates, and drops names that are both
    /// added and removed (the request is contradictory, so nothing changes for them).
    #[must_use]
    pub fn normalized(self) -> Self {
        fn clean(names: Vec<String>) -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for name in names {
                let name = name.trim();
                if !name.is_empty() && !out.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                    out.push(name.to_owned());
                }
            }
            out
        }
        let add = clean(self.add);
        let remove = clean(self.remove);
        let both = |n: &String, other: &[String]| other.iter().any(|o| o.eq_ignore_ascii_case(n));
        Self {
            add: add.iter().filter(|n| !both(n, &remove)).cloned().collect(),
            remove: remove.iter().filter(|n| !both(n, &add)).cloned().collect(),
        }
    }
}

/// One label of the repo, for the label picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LabelInfo {
    pub name: String,
    /// Hex colour without `#`.
    pub color: String,
    /// The status this label stands for (mapping or standard label), if any.
    pub status: Option<Status>,
}

/// Current labels of an issue and the labels of its repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IssueLabels {
    pub current: Vec<String>,
    pub available: Vec<LabelInfo>,
}

/// The status `label` stands for: the mapping first, then the standard labels.
#[must_use]
pub fn status_of(label: &str, mapping: &StatusMapping) -> Option<Status> {
    mapping
        .lookup(label)
        .or_else(|| Status::from_standard_label(label))
}

/// The label that sets `target`: the first mapped label for it, otherwise the standard label.
#[must_use]
pub fn status_label(target: Status, mapping: &StatusMapping) -> String {
    mapping
        .label_for(target)
        .unwrap_or_else(|| target.standard_label())
        .to_owned()
}

/// Labels to change on an issue carrying `current` so it resolves to `target`.
#[must_use]
pub fn status_change(current: &[String], target: Status, mapping: &StatusMapping) -> LabelChange {
    let mapped = mapping.label_for(target).is_some();
    // A label already on the issue that sets `target` in the strongest tier stays.
    let fits = |label: &str| match mapping.lookup(label) {
        Some(status) => status == target,
        None => !mapped && Status::from_standard_label(label) == Some(target),
    };
    // An orchestrated issue keeps the orchestrator's vocabulary, so its worker still sees it.
    let workflow = current
        .iter()
        .any(|l| mapping.lookup(l).is_none() && Status::from_workflow_label(l).is_some());
    let add = if current.iter().any(|l| fits(l)) {
        Vec::new()
    } else if workflow && !mapped {
        vec![target.workflow_label().to_owned()]
    } else {
        vec![status_label(target, mapping)]
    };
    let remove = current
        .iter()
        .filter(|l| status_of(l, mapping).is_some_and(|s| s != target))
        .cloned()
        .collect();
    LabelChange { add, remove }
}

const fn status_color(status: Status) -> &'static str {
    match status {
        Status::Open => "c5def5",
        Status::InProgress => "fbca04",
        Status::InReview => "1d76db",
        Status::Blocked => "b60205",
        Status::NeedsUser => "d93f0b",
    }
}

async fn forge_err(err: ForgeError, adapter: &dyn ForgeAdapter) -> AnswerError {
    SnapshotError::from_forge(err, adapter).await.into()
}

/// Adds first, then removes: when adding fails, nothing was taken away.
async fn apply(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    kind: IssueKind,
    change: &LabelChange,
) -> Result<(), ForgeError> {
    if !change.add.is_empty() {
        adapter.add_labels(repo, number, kind, &change.add).await?;
    }
    for label in &change.remove {
        adapter.remove_label(repo, number, kind, label).await?;
    }
    Ok(())
}

/// Current labels of `repo#number` and every label of the repo, each with its status meaning.
///
/// # Errors
/// [`AnswerError`] with the same categories as the snapshot.
pub async fn issue_labels(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    mapping: &StatusMapping,
) -> Result<IssueLabels, AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    let issue = match adapter.get_issue(&repo, number, kind).await {
        Ok(issue) => issue,
        Err(err) => return Err(forge_err(err, adapter).await),
    };
    let mut available: Vec<LabelInfo> = match adapter.repo_labels(&repo).await {
        Ok(labels) => labels
            .into_iter()
            .map(|l| LabelInfo {
                status: status_of(&l.spec.name, mapping),
                name: l.spec.name,
                color: l.spec.color,
            })
            .collect(),
        Err(err) => return Err(forge_err(err, adapter).await),
    };
    available.sort_by_key(|l| l.name.to_lowercase());
    Ok(IssueLabels {
        current: issue.labels,
        available,
    })
}

/// Sets the status of `repo#number` to `target` by labels and returns what changed. The labels
/// are read fresh from the forge, so a stale list in the app cannot drop a label. A status label
/// the repo does not have yet is created (Gitea rejects unknown names; GitHub and GitLab create
/// them on their own).
///
/// # Errors
/// [`AnswerError`] with the same categories as the snapshot.
pub async fn set_status(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    target: Status,
    mapping: &StatusMapping,
) -> Result<LabelChange, AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    let issue = match adapter.get_issue(&repo, number, kind).await {
        Ok(issue) => issue,
        Err(err) => return Err(forge_err(err, adapter).await),
    };
    let change = status_change(&issue.labels, target, mapping);
    let result = match apply(adapter, &repo, number, kind, &change).await {
        Err(ForgeError::Rejected { .. }) if !change.add.is_empty() => {
            let spec = LabelSpec {
                name: status_label(target, mapping),
                color: status_color(target).to_owned(),
                description: String::new(),
            };
            match adapter.put_repo_label(&repo, None, &spec).await {
                Ok(()) => apply(adapter, &repo, number, kind, &change).await,
                Err(err) => Err(err),
            }
        }
        other => other,
    };
    match result {
        Ok(()) => Ok(change),
        Err(err) => Err(forge_err(err, adapter).await),
    }
}

/// Adds and removes labels of `repo#number` by name.
///
/// # Errors
/// [`AnswerError::Invalid`] when nothing would change, otherwise the snapshot categories.
pub async fn change_labels(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    change: LabelChange,
) -> Result<LabelChange, AnswerError> {
    let change = change.normalized();
    if change.is_empty() {
        return Err(AnswerError::Invalid("no label to change".into()));
    }
    let repo = find_repo(adapter, repo).await?;
    match apply(adapter, &repo, number, kind, &change).await {
        Ok(()) => Ok(change),
        Err(err) => Err(forge_err(err, adapter).await),
    }
}

/// Which way an issue's priority moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorityStep {
    /// One step towards `priority:p0`.
    Up,
    /// One step towards `priority:p3`.
    Down,
    /// Straight to `priority:p<n>` (#1707: the release view's batch edit); above
    /// [`PRIORITY_LOWEST`] counts as the lowest.
    To(u32),
}

/// The lowest priority of the catalog (`priority:p3`); `priority:p0` is the highest.
pub const PRIORITY_LOWEST: u32 = 3;

/// What a priority change did on the forge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PriorityChange {
    /// The priority before: the best priority label, or the default when the issue had none.
    pub from: u32,
    /// The priority now; equal to `from` when it was at the end already and nothing changed.
    pub to: u32,
    /// The label the issue carries now (the profile's name of `priority:p<to>`).
    pub label: String,
    pub change: LabelChange,
}

/// The priority of an issue carrying `current` as the dispatcher reads it (the best priority
/// label, legacy and renamed labels count; without one the type, see
/// [`catalog::issue_priority`]) and the labels that set it.
fn priority_of<'a>(current: &'a [String], profile: &Profile) -> (u32, Vec<&'a String>) {
    let held: Vec<(&String, u32)> = current
        .iter()
        .filter_map(|l| catalog::priority(profile.canonical(l)).map(|p| (l, p)))
        .collect();
    let best = catalog::issue_priority(current.iter().map(|l| profile.canonical(l)));
    (best, held.into_iter().map(|(l, _)| l).collect())
}

/// The labels that move an issue carrying `current` one priority `step`: an issue without a
/// priority label starts at the default (`priority:p2`, a bug at `priority:p1`), so raising it
/// gives `priority:p1` (`priority:p0`). Every
/// other priority label goes, so the issue carries exactly one afterwards. At `priority:p0`
/// (raising) or `priority:p3` (lowering) nothing changes.
#[must_use]
pub fn priority_change(
    current: &[String],
    step: PriorityStep,
    profile: &Profile,
) -> PriorityChange {
    let (from, held) = priority_of(current, profile);
    let to = match step {
        PriorityStep::Up => from.saturating_sub(1),
        PriorityStep::Down => (from + 1).min(PRIORITY_LOWEST),
        PriorityStep::To(level) => level.min(PRIORITY_LOWEST),
    };
    let label = profile.name(&format!("priority:p{to}")).to_owned();
    // A set level leaves exactly its label (#1707); a step at the end changes nothing.
    let exact = held.iter().all(|l| **l == label);
    if to == from && !held.is_empty() && (exact || !matches!(step, PriorityStep::To(_))) {
        return PriorityChange {
            from,
            to,
            label,
            change: LabelChange::default(),
        };
    }
    let add = if held.iter().any(|l| **l == label) {
        Vec::new()
    } else {
        vec![label.clone()]
    };
    let remove = held.into_iter().filter(|l| **l != label).cloned().collect();
    PriorityChange {
        from,
        to,
        label,
        change: LabelChange { add, remove },
    }
}

/// Moves the priority of `repo#number` one `step` by swapping its priority label and
/// returns what changed. The labels are read fresh from the forge; a priority label the repo does
/// not have yet is created in the catalog colour (Gitea rejects unknown names).
///
/// # Errors
/// [`AnswerError`] with the same categories as the snapshot.
pub async fn set_priority(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    step: PriorityStep,
    profile: &Profile,
) -> Result<PriorityChange, AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    let issue = match adapter.get_issue(&repo, number, kind).await {
        Ok(issue) => issue,
        Err(err) => return Err(forge_err(err, adapter).await),
    };
    let moved = priority_change(&issue.labels, step, profile);
    if moved.change.is_empty() {
        return Ok(moved);
    }
    let result = match apply(adapter, &repo, number, kind, &moved.change).await {
        Err(ForgeError::Rejected { .. }) if !moved.change.add.is_empty() => {
            let spec = profile
                .catalog()
                .into_iter()
                .find(|s| s.name == moved.label)
                .unwrap_or_else(|| LabelSpec {
                    name: moved.label.clone(),
                    color: "fbca04".to_owned(),
                    description: String::new(),
                });
            match adapter.put_repo_label(&repo, None, &spec).await {
                Ok(()) => apply(adapter, &repo, number, kind, &moved.change).await,
                Err(err) => Err(err),
            }
        }
        other => other,
    };
    match result {
        Ok(()) => Ok(moved),
        Err(err) => Err(forge_err(err, adapter).await),
    }
}

#[cfg(test)]
mod tests;
