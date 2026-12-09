//! Tidying up releases by hand (#1476): "Release entfernen …" in the release view. A release the
//! person does not want (made by mistake, by an earlier tool or an agent) goes away in one
//! confirmed step, and nothing is lost on the way:
//!
//! - **Open issues** move first, where the person says: into the next release (the one that is
//!   next once this one is gone, else back to `release:next`), into another open release, or out
//!   of every release ([`Destination`]).
//! - **Closed issues** lose the link when the milestone is deleted (every forge drops it from its
//!   issues itself). Closing instead keeps the milestone and its closed issues, unless the person
//!   unlinks them too.
//! - **Delete or close.** Deleting removes the milestone on the forge; closing keeps it closed
//!   (no forge can undo a delete, so the dialog offers both). A GitLab group milestone belongs
//!   to the group and is refused ([`Refusal::GroupMilestone`]), as is a release whose run is in
//!   progress ([`Refusal::RunActive`]) and deleting one that was published
//!   ([`Refusal::Published`]).
//! - **Tags.** A tag Gitoodo itself made for this release (a run's tag step) while the release
//!   was never published can go with it ([`Preview::tag`]); a tag with a forge release, a tag on
//!   another commit and a tag Gitoodo did not make are never touched.
//!
//! [`preview`] only reads; [`remove`] reads the same facts again and writes only what the
//! preview showed. Every removal is an audit event (`release.milestone_removed`).

use super::config::Profile;
use super::release::{
    Destination, PARALLEL_WRITES, assign_in, forge, next_release_milestone, open_releases,
};
use super::release_run::{self, ReleaseRun, RunStatus, StepState};
use super::version::tag_name;
use crate::answer::{AnswerError, find_repo};
use crate::forge::ForgeAdapter;
use crate::forge::maintenance::{ManagedIssue, Milestone};
use crate::forge::release::{same_commit, tag_name_problem};
use crate::model::{ForgeKind, Repo};
use futures_util::StreamExt;
use futures_util::stream::FuturesOrdered;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How the release goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The milestone is deleted on the forge.
    Delete,
    /// The milestone stays, closed.
    Close,
}

impl Mode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Close => "close",
        }
    }
}

/// What the person chose in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The milestone's forge id.
    pub milestone: u64,
    pub mode: Mode,
    /// Where its open issues go.
    pub open_to: Destination,
    /// With [`Mode::Close`]: the closed issues leave the milestone too. Deleting always unlinks.
    #[serde(default)]
    pub unlink_closed: bool,
    /// The tag of [`Preview::tag`] goes too.
    #[serde(default)]
    pub delete_tag: bool,
}

/// How far a removal is (#1512), for the row that shows it while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Progress {
    /// The open issues move: `done` of `total`.
    Move { done: usize, total: usize },
    /// The finished issues leave it (closing with unlinking): `done` of `total`.
    Unlink { done: usize, total: usize },
    /// The milestone itself is deleted or closed.
    Milestone,
    /// The own tag goes.
    Tag,
}

/// Why a release cannot go (or not this way).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Refusal {
    /// No open milestone with that id.
    NotFound,
    /// A GitLab group milestone: shared by the group's projects, changed only in the group.
    GroupMilestone,
    /// A release run of it is in progress (pending, running or failed): finish or discard it
    /// first.
    RunActive { version: String },
    /// It was published (a forge release of `tag`): it can be closed, not deleted.
    Published { tag: String },
}

/// One open issue of the release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub number: u64,
    pub title: String,
}

/// Another open release the open issues can go to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Other {
    pub id: u64,
    pub title: String,
}

/// What removing the release would do, for the dialog. Only reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub id: u64,
    pub title: String,
    /// It is the next release now.
    pub next: bool,
    pub open: Vec<Item>,
    pub closed: usize,
    /// The other open releases, the next one first.
    pub others: Vec<Other>,
    /// The release that is next once this one is gone; `None`: the next release has no version
    /// then (`release:next`).
    pub next_after: Option<String>,
    /// Refuses every way.
    pub refusal: Option<Refusal>,
    /// Refuses deleting only (closing is fine).
    pub delete_refusal: Option<Refusal>,
    /// A tag Gitoodo made for this release that was never published; it can go with it.
    pub tag: Option<String>,
}

/// What [`remove`] did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub title: String,
    pub mode: Mode,
    /// Open issues that moved.
    pub moved: Vec<u64>,
    /// The release they moved to; `None` for out of every release and for the next release
    /// without a version.
    #[serde(default)]
    pub moved_to: Option<String>,
    /// Closed issues that left the milestone by hand (closing with `unlink_closed`).
    pub unlinked: Vec<u64>,
    /// The tag that was deleted.
    pub tag_deleted: Option<String>,
    /// The tag that was to go but the forge refused; the release is gone all the same.
    pub tag_failed: Option<String>,
}

/// The answer of [`remove`]: done, or refused before anything was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Removal {
    Done(Outcome),
    Refused { refusal: Refusal },
}

/// An open run of this release that is not done: pending, running or failed (a discarded run
/// no longer counts).
pub(super) fn active_run(runs: &[ReleaseRun], id: u64) -> Option<&ReleaseRun> {
    runs.iter()
        .find(|r| r.event.milestone.id == id && r.status != RunStatus::Done)
}

/// The tags Gitoodo made for milestone `id`: the tag of every run (open or discarded) whose tag
/// step is done, with the commit it was made on.
fn own_tags(runs: &[ReleaseRun], id: u64) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for run in runs.iter().filter(|r| r.event.milestone.id == id) {
        let tagged = run.steps.iter().any(|s| {
            matches!(s.step, release_run::ReleaseStep::CreateTag { .. })
                && s.state == StepState::Done
        });
        if tagged && !out.iter().any(|(t, _)| *t == run.event.tag) {
            out.push((run.event.tag.clone(), run.event.commit.clone()));
        }
    }
    out
}

/// The runs of `account`'s `repo`: the open ones, and with them the discarded ones.
pub(super) fn runs_of(
    state_dir: &Path,
    account: &str,
    repo: &str,
) -> (Vec<ReleaseRun>, Vec<ReleaseRun>) {
    let open = release_run::runs(state_dir, Some(account), Some(repo));
    let mut all = open.clone();
    all.extend(
        release_run::discarded(state_dir)
            .into_iter()
            .map(|d| d.run)
            .filter(|r| r.event.account == account && r.event.repo == repo),
    );
    (open, all)
}

/// The facts read for one removal.
struct Facts {
    repo: Repo,
    milestones: Vec<Milestone>,
    published: BTreeSet<u64>,
    issues: Vec<ManagedIssue>,
    preview: Preview,
}

async fn facts(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    prefix: &str,
    state_dir: &Path,
    account: &str,
    full_name: &str,
    id: u64,
) -> Result<Facts, AnswerError> {
    let repo = find_repo(adapter, full_name).await?;
    let read = adapter.milestones(&repo).await;
    let milestones = forge(adapter, read).await?;
    let empty = |refusal| Preview {
        id,
        title: String::new(),
        next: false,
        open: Vec::new(),
        closed: 0,
        others: Vec::new(),
        next_after: None,
        refusal: Some(refusal),
        delete_refusal: None,
        tag: None,
    };
    let Some(milestone) = milestones.iter().find(|m| m.id == id && m.open).cloned() else {
        return Ok(Facts {
            repo,
            milestones,
            published: BTreeSet::new(),
            issues: Vec::new(),
            preview: empty(Refusal::NotFound),
        });
    };
    let read = adapter.milestone_issues(&repo, &milestone).await;
    let issues = forge(adapter, read).await?;
    let (open_runs, runs) = runs_of(state_dir, account, full_name);
    let remaining: Vec<Milestone> = milestones.iter().filter(|m| m.id != id).cloned().collect();
    let published = super::published::published(adapter, &repo, prefix, &milestones).await;
    let next_now = next_release_milestone(&super::published::upcoming(&milestones, &published))
        .ok()
        .flatten()
        .map(|m| m.id);
    let upcoming = super::published::upcoming(&remaining, &published);
    let next_after = next_release_milestone(&upcoming).ok().flatten();
    let mut others: Vec<Other> = open_releases(&remaining)
        .map(|m| Other {
            id: m.id,
            title: m.title.clone(),
        })
        .collect();
    others.sort_by_key(|o| Some(o.id) != next_after.map(|m| m.id));
    let refusal = if kind == ForgeKind::GitLab && milestone.group_id.is_some() {
        Some(Refusal::GroupMilestone)
    } else {
        active_run(&open_runs, id).map(|run| Refusal::RunActive {
            version: run.event.version.clone(),
        })
    };
    // Published: a forge release (not a draft) of the title's tag or of a tag a run made.
    let mut tags: Vec<(String, Option<String>)> = own_tags(&runs, id);
    let mut names: Vec<String> = tags.iter().map(|(t, _)| t.clone()).collect();
    let title = milestone.title.trim().to_owned();
    let tag = tag_name(prefix, &title);
    if tag_name_problem(&tag).is_none() && !names.contains(&tag) {
        names.push(tag);
    }
    let mut delete_refusal = None;
    let mut released: Vec<String> = Vec::new();
    for name in &names {
        match adapter.release_by_tag(&repo, name).await {
            Ok(Some(found)) => {
                released.push(name.clone());
                if !found.draft && delete_refusal.is_none() {
                    delete_refusal = Some(Refusal::Published { tag: name.clone() });
                }
            }
            Ok(None) => {}
            // Unknown: such a tag is never offered for deletion.
            Err(_) => released.push(name.clone()),
        }
    }
    tags.retain(|(t, _)| !released.contains(t));
    let mut tag = None;
    for (name, commit) in tags {
        // Still there and still where Gitoodo put it; a tag made again by someone else stays.
        if let Ok(Some(found)) = adapter.tag(&repo, &name).await
            && commit
                .as_deref()
                .is_some_and(|c| same_commit(c, &found.commit))
        {
            tag = Some(name);
            break;
        }
    }
    let open = issues
        .iter()
        .filter(|i| i.issue.open)
        .map(|i| Item {
            number: i.issue.number,
            title: i.issue.title.clone(),
        })
        .collect();
    let closed = issues.iter().filter(|i| !i.issue.open).count();
    let preview = Preview {
        id,
        title,
        next: next_now == Some(id),
        open,
        closed,
        others,
        next_after: next_after.map(|m| m.title.clone()),
        refusal,
        delete_refusal,
        tag,
    };
    Ok(Facts {
        repo,
        milestones,
        published,
        issues,
        preview,
    })
}

/// What removing milestone `id` of `account`'s `full_name` would do. Writes nothing.
///
/// # Errors
/// The snapshot's categories (the forge refused or is unreachable).
pub async fn preview(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    prefix: &str,
    state_dir: &Path,
    account: &str,
    full_name: &str,
    id: u64,
) -> Result<Preview, AnswerError> {
    Ok(
        facts(adapter, kind, prefix, state_dir, account, full_name, id)
            .await?
            .preview,
    )
}

/// Removes the release as `request` says, after the same checks as [`preview`]: the open issues
/// move, the closed ones leave it when asked, the milestone is deleted or closed, and the own
/// unpublished tag goes when asked. Nothing is written when it is refused.
///
/// # Errors
/// [`AnswerError::Invalid`] for a destination that is no other open release, else the
/// snapshot's categories. A failure after the first write leaves what was done (the issues that
/// moved stay moved); the release view shows the state on its next read.
#[expect(
    clippy::too_many_arguments,
    reason = "the account, the repository, the choice and where its progress goes"
)]
pub async fn remove(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    prefix: &str,
    profile: &Profile,
    state_dir: &Path,
    account: &str,
    full_name: &str,
    request: Request,
    on_progress: &(dyn Fn(Progress) + Sync),
) -> Result<Removal, AnswerError> {
    let Facts {
        repo,
        milestones,
        published,
        issues,
        preview,
    } = facts(
        adapter,
        kind,
        prefix,
        state_dir,
        account,
        full_name,
        request.milestone,
    )
    .await?;
    if let Some(refusal) = preview.refusal {
        return Ok(Removal::Refused { refusal });
    }
    if request.mode == Mode::Delete
        && let Some(refusal) = preview.delete_refusal
    {
        return Ok(Removal::Refused { refusal });
    }
    if let Destination::Release { id } = request.open_to
        && !preview.others.iter().any(|o| o.id == id)
    {
        return Err(AnswerError::Invalid(
            "the open issues can only go to another open release".into(),
        ));
    }
    let Some(milestone) = milestones
        .iter()
        .find(|m| m.id == request.milestone)
        .cloned()
    else {
        return Ok(Removal::Refused {
            refusal: Refusal::NotFound,
        });
    };
    let open: Vec<u64> = preview.open.iter().map(|i| i.number).collect();
    let total = open.len();
    let mut moved = Vec::new();
    if total > 0 {
        on_progress(Progress::Move { done: 0, total });
    }
    for chunk in open.chunks(super::release::MAX_MEMBERSHIP) {
        let before = moved.len();
        let count = AtomicUsize::new(0);
        let tick = || {
            let done = before + count.fetch_add(1, Ordering::Relaxed) + 1;
            on_progress(Progress::Move { done, total });
        };
        moved.extend(
            assign_in(
                adapter,
                profile,
                &repo,
                &milestones,
                &published,
                Some(milestone.id),
                // Only this release's issues are read, and all of its open ones move: split
                // parts outside it join their parent's release in the hygiene's next pass.
                (&issues, &[]),
                chunk,
                request.open_to,
                &tick,
            )
            .await?,
        );
    }
    // Out of every release: an open issue still in the milestone leaves it (closing keeps it).
    let mut unlinked = Vec::new();
    if request.mode == Mode::Close && request.unlink_closed {
        let closed: Vec<u64> = issues
            .iter()
            .filter(|i| !i.issue.open)
            .map(|i| i.issue.number)
            .collect();
        let total = closed.len();
        let mut waiting = closed.into_iter();
        let mut writes = FuturesOrdered::new();
        for number in waiting.by_ref().take(PARALLEL_WRITES) {
            writes.push_back(unlink(adapter, &repo, number));
        }
        while let Some(number) = writes.next().await {
            unlinked.push(number?);
            on_progress(Progress::Unlink {
                done: unlinked.len(),
                total,
            });
            if let Some(number) = waiting.next() {
                writes.push_back(unlink(adapter, &repo, number));
            }
        }
    }
    on_progress(Progress::Milestone);
    let result = match request.mode {
        Mode::Delete => adapter.delete_milestone(&repo, &milestone).await,
        Mode::Close => adapter.close_milestone(&repo, milestone.id).await,
    };
    forge(adapter, result).await?;
    let (mut tag_deleted, mut tag_failed) = (None, None);
    if request.delete_tag
        && let Some(tag) = preview.tag.clone()
    {
        on_progress(Progress::Tag);
        match adapter.delete_tag(&repo, &tag).await {
            Ok(()) => tag_deleted = Some(tag),
            Err(_) => tag_failed = Some(tag),
        }
    }
    tracing::info!(
        target: crate::logging::AUDIT_TARGET,
        event = "release.milestone_removed",
        repo = %repo.full_name,
        title = %preview.title,
        mode = request.mode.as_str(),
        moved = moved.len(),
        unlinked = unlinked.len(),
        closed_issues = preview.closed,
        tag = tag_deleted.as_deref().unwrap_or(""),
        "release milestone removed"
    );
    // Where the open issues went, by name, for the note in the app.
    let moved_to = match request.open_to {
        Destination::Release { id } => preview
            .others
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.title.clone()),
        Destination::Next => preview.next_after.clone(),
        Destination::None => None,
    };
    Ok(Removal::Done(Outcome {
        moved_to,
        title: preview.title,
        mode: request.mode,
        moved,
        unlinked,
        tag_deleted,
        tag_failed,
    }))
}

/// A finished issue leaves the milestone; returns its number.
async fn unlink(adapter: &dyn ForgeAdapter, repo: &Repo, number: u64) -> Result<u64, AnswerError> {
    let result = adapter.set_milestone(repo, number, None).await;
    forge(adapter, result).await.map(|()| number)
}

#[cfg(test)]
mod tests;
