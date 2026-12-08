//! Editing a release afterwards (#1499): its version, due date and description, closing and
//! reopening, from the release element of the release view. The forge keeps a release as a
//! milestone; this module is the one place the app changes one by hand.
//!
//! - **Version.** A new title must be a version ([`is_release_title`]), or the release would
//!   silently stop being one, and must not be taken by another milestone. A title outside the
//!   repository's version scheme only warns ([`Warning::OffScheme`]), and so does a version whose
//!   tag exists already ([`Warning::TagExists`], #1419): completing it would meet that tag. A
//!   tag that cannot be read never warns. A release whose run is in progress keeps its version
//!   ([`Refusal::RunActive`]): the run's tag and notes carry it.
//! - **Due date.** Set or moved on every forge; removed only where the forge can
//!   ([`can_clear_due`]: Forgejo/Gitea cannot, [`Refusal::ClearDue`]).
//! - **Which release is next.** A change that makes another release the next one (a new
//!   version or due date reorders them, closing the next one, reopening an older release from
//!   the closed ones) warns first
//!   ([`Warning::NextChanges`]): the autopilot then works on the other one. The person
//!   confirms and the same request comes again with `confirmed`.
//! - A GitLab group milestone belongs to the group and is refused ([`Refusal::GroupMilestone`]).
//!
//! [`view`] only reads; [`edit`] reads again and writes once. Every edit is an audit event
//! (`release.milestone_edited`) with its trigger.

use super::release::{forge, next_release_milestone};
use super::release_remove::{active_run, runs_of};
use super::version::{VersionConfig, fits_scheme, tag_name};
use crate::answer::{AnswerError, find_repo};
use crate::forge::ForgeAdapter;
use crate::forge::maintenance::Milestone;
use crate::forge::release::{
    MilestoneEdit, can_clear_due, is_release_title, short_sha, tag_name_problem,
};
use crate::model::ForgeKind;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What happens to the due date.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DueChange {
    #[default]
    Keep,
    /// `YYYY-MM-DD`.
    Set {
        date: String,
    },
    Clear,
}

/// Where the edit came from, for the audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// "Bearbeiten …" confirmed.
    EditDialog,
    /// "Datum verschieben" at an overdue date.
    MoveDate,
    /// "Wieder öffnen" after closing.
    Reopen,
    /// "Wieder öffnen" of an older release under "N abgeschlossen" (#1419): unlike the undo of
    /// a close it can make another release the next one, so it warns like an edit.
    ReopenClosed,
}

impl Trigger {
    const fn as_str(self) -> &'static str {
        match self {
            Self::EditDialog => "edit_dialog",
            Self::MoveDate => "move_date",
            Self::Reopen => "reopen",
            Self::ReopenClosed => "reopen_closed",
        }
    }
}

/// What the person changed; absent fields stay as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub milestone: u64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub due: DueChange,
    #[serde(default)]
    pub description: Option<String>,
    /// `false` closes, `true` reopens.
    #[serde(default)]
    pub open: Option<bool>,
    pub trigger: Trigger,
    /// The person saw the warnings of an earlier answer and saves anyway.
    #[serde(default)]
    pub confirmed: bool,
}

/// Why the edit cannot be saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Refusal {
    NotFound,
    GroupMilestone,
    /// The new title is no version: the milestone would stop being a release.
    NotVersion,
    /// Another milestone has this title already.
    Taken {
        title: String,
    },
    /// The date is no `YYYY-MM-DD`.
    BadDate,
    /// The forge cannot remove a due date (Forgejo/Gitea).
    ClearDue,
    /// A release run of it is in progress; its version stays until the run is done or discarded.
    RunActive {
        version: String,
    },
}

/// What the person should know before saving.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "warning", rename_all = "snake_case")]
pub enum Warning {
    /// Another release becomes the next one (`after`; `None`: none, or two tie and planning
    /// pauses, `tie`).
    NextChanges {
        before: Option<String>,
        after: Option<String>,
        tie: bool,
    },
    /// The title is a version, but not in the repository's scheme (`scheme`: its kind).
    OffScheme { scheme: String },
    /// The repository has a tag named like the new version already (`commit`: short id), made
    /// by hand or by an earlier release (#1419).
    TagExists { tag: String, commit: String },
}

/// The release as the dialog starts from. Only reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub id: u64,
    pub title: String,
    pub due: Option<String>,
    pub description: String,
    pub open: bool,
    /// A GitLab group milestone: edited in the group, not here.
    pub group: bool,
    pub can_clear_due: bool,
    /// The titles of the repository's other milestones, open or closed.
    pub taken: Vec<String>,
    /// The version of a release run in progress: the version cannot change meanwhile.
    pub run: Option<String>,
}

/// The release after the edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub title: String,
    pub due: Option<String>,
    pub open: bool,
    /// The next release afterwards.
    pub next: Option<String>,
}

/// The answer of [`edit`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Edited {
    Done(Saved),
    Refused {
        refusal: Refusal,
    },
    /// Nothing was written: the person confirms these first.
    Confirm {
        warnings: Vec<Warning>,
    },
}

fn valid_date(date: &str) -> bool {
    let parts: Vec<&str> = date.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        return false;
    };
    let digits = |s: &str, n: usize| s.len() == n && s.chars().all(|c| c.is_ascii_digit());
    if !(digits(y, 4) && digits(m, 2) && digits(d, 2)) {
        return false;
    }
    let (m, d): (u32, u32) = (m.parse().unwrap_or(0), d.parse().unwrap_or(0));
    (1..=12).contains(&m) && (1..=31).contains(&d)
}

/// The milestone list as it would be after `request`, for the next-release check.
fn applied(milestones: &[Milestone], request: &Request) -> Vec<Milestone> {
    milestones
        .iter()
        .map(|m| {
            if m.id != request.milestone {
                return m.clone();
            }
            let mut m = m.clone();
            if let Some(title) = &request.title {
                m.title = title.trim().to_owned();
            }
            match &request.due {
                DueChange::Keep => {}
                DueChange::Set { date } => m.due = Some(date.clone()),
                DueChange::Clear => m.due = None,
            }
            if let Some(open) = request.open {
                m.open = open;
            }
            m
        })
        .collect()
}

/// What `request` would change about the next release, `None` when nothing.
fn next_change(before: &[Milestone], after: &[Milestone]) -> Option<Warning> {
    let id = |r: Result<Option<&Milestone>, String>| r.map(|m| m.map(|m| (m.id, m.title.clone())));
    let was = id(next_release_milestone(before));
    let will = id(next_release_milestone(after));
    let same = match (&was, &will) {
        (Ok(a), Ok(b)) => a.as_ref().map(|m| m.0) == b.as_ref().map(|m| m.0),
        _ => was.is_err() && will.is_err(),
    };
    if same {
        return None;
    }
    let title = |r: &Result<Option<(u64, String)>, String>| {
        r.as_ref().ok().cloned().flatten().map(|(_, t)| t)
    };
    Some(Warning::NextChanges {
        before: title(&was),
        after: title(&will),
        tie: will.is_err(),
    })
}

/// The release `id` of `account`'s `full_name` as the dialog starts from. Writes nothing.
///
/// # Errors
/// The snapshot's categories (the forge refused or is unreachable); `Ok(None)` without such a
/// milestone.
pub async fn view(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    state_dir: &Path,
    account: &str,
    full_name: &str,
    id: u64,
) -> Result<Option<View>, AnswerError> {
    let repo = find_repo(adapter, full_name).await?;
    let read = adapter.milestones(&repo).await;
    let milestones = forge(adapter, read).await?;
    let Some(m) = milestones.iter().find(|m| m.id == id) else {
        return Ok(None);
    };
    let (open_runs, _) = runs_of(state_dir, account, full_name);
    Ok(Some(View {
        id,
        title: m.title.clone(),
        due: m.due.clone(),
        description: m.description.clone(),
        open: m.open,
        group: kind == ForgeKind::GitLab && m.group_id.is_some(),
        can_clear_due: can_clear_due(kind),
        taken: milestones
            .iter()
            .filter(|o| o.id != id)
            .map(|o| o.title.clone())
            .collect(),
        run: active_run(&open_runs, id).map(|r| r.event.version.clone()),
    }))
}

/// Saves `request` after the checks of the module docs: refused or warned before anything is
/// written, else one edit of the milestone and the audit event `release.milestone_edited`.
///
/// # Errors
/// The snapshot's categories (the forge refused or is unreachable).
pub async fn edit(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    config: &VersionConfig,
    state_dir: &Path,
    account: &str,
    full_name: &str,
    request: &Request,
) -> Result<Edited, AnswerError> {
    let refused = |refusal| Ok(Edited::Refused { refusal });
    let repo = find_repo(adapter, full_name).await?;
    let read = adapter.milestones(&repo).await;
    let milestones = forge(adapter, read).await?;
    let Some(milestone) = milestones
        .iter()
        .find(|m| m.id == request.milestone)
        .cloned()
    else {
        return refused(Refusal::NotFound);
    };
    if kind == ForgeKind::GitLab && milestone.group_id.is_some() {
        return refused(Refusal::GroupMilestone);
    }
    let title = request
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| *t != milestone.title.trim());
    let mut warnings = Vec::new();
    if let Some(title) = title {
        if !is_release_title(title) {
            return refused(Refusal::NotVersion);
        }
        if let Some(other) = milestones
            .iter()
            .find(|m| m.id != milestone.id && m.title.trim().eq_ignore_ascii_case(title))
        {
            return refused(Refusal::Taken {
                title: other.title.clone(),
            });
        }
        let (open_runs, _) = runs_of(state_dir, account, full_name);
        if let Some(run) = active_run(&open_runs, milestone.id) {
            return refused(Refusal::RunActive {
                version: run.event.version.clone(),
            });
        }
        if !fits_scheme(&config.scheme, title) {
            warnings.push(Warning::OffScheme {
                scheme: config.scheme.kind().to_owned(),
            });
        }
        // The release's tag: the repository's tag prefix before the version.
        let tag = tag_name(&config.tag_prefix, title);
        if tag_name_problem(&tag).is_none()
            && let Ok(Some(found)) = adapter.tag(&repo, &tag).await
        {
            warnings.push(Warning::TagExists {
                tag: found.name,
                commit: short_sha(&found.commit),
            });
        }
    }
    match &request.due {
        DueChange::Set { date } if !valid_date(date) => return refused(Refusal::BadDate),
        DueChange::Clear if milestone.due.is_some() && !can_clear_due(kind) => {
            return refused(Refusal::ClearDue);
        }
        _ => {}
    }
    let due = match &request.due {
        DueChange::Set { date } if milestone.due.as_deref() != Some(date.as_str()) => {
            Some(date.clone())
        }
        _ => None,
    };
    let clear_due = request.due == DueChange::Clear && milestone.due.is_some();
    let description = request
        .description
        .clone()
        .filter(|d| *d != milestone.description);
    let open = request.open.filter(|o| *o != milestone.open);
    let effective = Request {
        title: title.map(str::to_owned),
        due: match (&due, clear_due) {
            (Some(date), _) => DueChange::Set { date: date.clone() },
            (None, true) => DueChange::Clear,
            (None, false) => DueChange::Keep,
        },
        open,
        ..request.clone()
    };
    let after = applied(&milestones, &effective);
    // "Wieder öffnen" undoes a close the person just made: it brings back what was, unasked.
    if request.trigger != Trigger::Reopen
        && let Some(change) = next_change(&milestones, &after)
    {
        warnings.insert(0, change);
    }
    if !warnings.is_empty() && !request.confirmed {
        return Ok(Edited::Confirm { warnings });
    }
    let change = MilestoneEdit {
        title: effective.title.clone(),
        description,
        due,
        clear_due,
        open,
    };
    let saved = if change == MilestoneEdit::default() {
        milestone.clone()
    } else {
        let result = adapter.edit_milestone(&repo, &milestone, &change).await;
        let saved = forge(adapter, result).await?;
        tracing::info!(
            target: crate::logging::AUDIT_TARGET,
            event = "release.milestone_edited",
            repo = %repo.full_name,
            title = %saved.title,
            from = %milestone.title,
            changes = %change.summary(),
            trigger = request.trigger.as_str(),
            "release milestone edited"
        );
        saved
    };
    let next = next_release_milestone(&after)
        .ok()
        .flatten()
        .map(|m| m.title.clone());
    Ok(Edited::Done(Saved {
        title: saved.title,
        due: saved.due,
        open: saved.open,
        next,
    }))
}

#[cfg(test)]
mod tests;
