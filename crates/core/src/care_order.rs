//! The care order for a person's pull request (#2374, #2376): a person with write access hands
//! their own open pull request over to Gitoodo, which then looks after it like one of its
//! workers' pull requests (checks, conflicts, review rounds). The order is written as a label on
//! the pull request, so the forge and the app read and change the same order:
//!
//! - [`catalog::CARE`] (`gitoodo:care`): Gitoodo looks after it, **the person merges**. This is
//!   the default; without an explicit choice Gitoodo never merges a handed-over pull request.
//! - [`catalog::CARE_MERGE`] (`gitoodo:care-merge`): Gitoodo looks after it and merges it once
//!   it may. Choosing it is the explicit merge choice; it wins when both labels are set.
//!
//! Removing the label withdraws the order. [`requested`] reads the order from a pull request's
//! labels, [`screen`] decides whether Gitoodo may take it (only the own open pull request of a
//! person with write access, no draft, no fork, no worker pull request), [`detect`] does that for
//! a repository's open pull requests with the authors' rights from the forge, and [`changes`]
//! compares a detection with the orders before it so a repeated detection reports nothing new.
//! A pull request whose author's account was deleted ([`PullStatus::author_gone`]) has nobody to
//! hand it over; then whoever set the care label answers for it and needs write access
//! ([`answerable`]). [`outside`] marks a person's pull request Gitoodo does not look after, so the
//! app can offer the handover. The app hands over,
//! withdraws or changes the merge choice through [`label_change`] and [`set`], which write the
//! same labels a person sets on the forge; [`state`] tells the app's pull request view where a
//! pull request stands and [`change`] checks and writes the app's handover, merge choice or
//! withdrawal (#2378). The dispatcher's part (binding a worker, stopping it on withdrawal) builds
//! on these.
//!
//! Nobody has to hand over an orphaned pull request ([`orphan`], #2604): the dispatcher adopts
//! a deleted author's pull request by itself (the same [`catalog::CARE_MERGE`] label, so every
//! gate above applies) and asks once per head commit about a living author's pull request that
//! rested for [`orphan::NO_ACTIVITY`], then applies the answer as these labels, a close, or
//! leaving it alone.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::forge::{ForgeAdapter, ForgeError};
use crate::labels::LabelChange;
use crate::model::{IssueKind, PullStatus, Repo};
use crate::orchestration::catalog;
use crate::orchestration::config::Profile;
use crate::orchestration::trust::Permission;

/// Who merges a handed-over pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeBy {
    /// The person merges it themselves; Gitoodo only gets it ready (the default).
    #[default]
    Person,
    /// Gitoodo merges it once checks, reviews and the repository's rules allow it. Only an
    /// explicit choice ([`catalog::CARE_MERGE`]) sets it.
    Gitoodo,
}

impl MergeBy {
    /// The canonical label that stands for this choice.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Person => catalog::CARE,
            Self::Gitoodo => catalog::CARE_MERGE,
        }
    }
}

/// An accepted care order: Gitoodo looks after pull request `number`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CareOrder {
    pub number: u64,
    /// Login of the person who opened it and handed it over.
    pub author: String,
    /// The branch Gitoodo pushes its repairs to; it lives in this repository.
    pub head_branch: String,
    pub merge_by: MergeBy,
}

/// Why Gitoodo does not take a pull request that carries a care label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// A draft is not ready to be looked after.
    Draft,
    /// The branch lives in a fork (or its repository is unknown): Gitoodo may not push there.
    Fork,
    /// The forge did not say who opened it.
    UnknownAuthor,
    /// The author has no write access to the repository (or the forge did not say).
    NoWriteAccess,
    /// The author's account was deleted, and the person who set the care label has no write
    /// access (or the forge does not say who set it).
    AuthorGone,
    /// Gitoodo's own pull request: its workers look after it already.
    WorkerPull,
}

impl Refusal {
    /// Stable key for logs and the app's texts.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Fork => "fork",
            Self::UnknownAuthor => "unknown_author",
            Self::NoWriteAccess => "no_write_access",
            Self::AuthorGone => "author_gone",
            Self::WorkerPull => "worker_pull",
        }
    }
}

/// What [`screen`] decided for one pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Verdict {
    /// No care label: not handed over.
    None,
    Accepted(CareOrder),
    Refused {
        number: u64,
        merge_by: MergeBy,
        reason: Refusal,
    },
}

/// What tells Gitoodo's own pull requests apart from a person's.
#[derive(Debug, Clone, Copy)]
pub struct Own<'a> {
    /// The dispatcher's branch prefix (`gitoodo`, branches `gitoodo/<n>-…`).
    pub branch_prefix: &'a str,
    /// Logins Gitoodo writes with on this forge host (its orchestrator account); empty while it
    /// writes with the person's own account.
    pub logins: &'a [String],
}

impl Own<'_> {
    fn is_worker_branch(&self, branch: &str) -> bool {
        let prefix = self.branch_prefix.trim_end_matches('/');
        !prefix.is_empty()
            && branch
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    }

    fn is_own_login(&self, login: &str) -> bool {
        self.logins.iter().any(|l| l.eq_ignore_ascii_case(login))
    }
}

/// The order `labels` (a pull request's actual labels) carry, read through the repository's
/// label names: `None` without a care label; the explicit merge choice wins over the default.
#[must_use]
pub fn requested(labels: &[String], profile: &Profile) -> Option<MergeBy> {
    let has = |canonical: &str| labels.iter().any(|l| profile.canonical(l) == canonical);
    if has(catalog::CARE_MERGE) {
        Some(MergeBy::Gitoodo)
    } else if has(catalog::CARE) {
        Some(MergeBy::Person)
    } else {
        None
    }
}

/// Whether `pull` is a worker's: opened by Gitoodo's account or from its branch prefix.
fn worker_pull(pull: &PullStatus, own: Own<'_>) -> bool {
    pull.by_orchestrator
        || own.is_worker_branch(&pull.head_branch)
        || own.is_own_login(pull.author.trim())
}

/// A person's open pull request outside Gitoodo's care: it carries no care label and is no
/// worker's pull request, so nobody but the person looks after it until they hand it over.
#[must_use]
pub fn outside(pull: &PullStatus, profile: &Profile, own: Own<'_>) -> bool {
    requested(&pull.labels, profile).is_none() && !worker_pull(pull, own)
}

/// Whether Gitoodo takes `pull`, whose responsible person holds `permission` on the repository:
/// its author, or for a deleted author whoever handed it over ([`answerable`]). The forge's
/// permission is asked only for pull requests that carry a care label ([`detect`]), so it is
/// `None` (unknown) otherwise. The checks run cheapest first; the first that fails is the reason.
#[must_use]
pub fn screen(
    pull: &PullStatus,
    permission: Option<Permission>,
    profile: &Profile,
    own: Own<'_>,
) -> Verdict {
    let Some(merge_by) = requested(&pull.labels, profile) else {
        return Verdict::None;
    };
    let refuse = |reason| Verdict::Refused {
        number: pull.number,
        merge_by,
        reason,
    };
    let author = pull.author.trim();
    if worker_pull(pull, own) {
        return refuse(Refusal::WorkerPull);
    }
    if pull.draft {
        return refuse(Refusal::Draft);
    }
    if pull.fork || pull.head_branch.is_empty() {
        return refuse(Refusal::Fork);
    }
    if author.is_empty() {
        return refuse(Refusal::UnknownAuthor);
    }
    if !permission.is_some_and(Permission::trusted) {
        return refuse(if pull.author_gone {
            Refusal::AuthorGone
        } else {
            Refusal::NoWriteAccess
        });
    }
    Verdict::Accepted(CareOrder {
        number: pull.number,
        author: author.to_owned(),
        head_branch: pull.head_branch.clone(),
        merge_by,
    })
}

/// The login whose write access decides `pull`'s care order: its author, or, when the author's
/// account was deleted, whoever last set a care label on it (from the forge's label events).
/// `None` when the forge does not say who set it; the order then stays refused.
pub async fn answerable(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    pull: &PullStatus,
    profile: &Profile,
) -> Option<String> {
    if !pull.author_gone {
        return Some(pull.author.trim().to_owned());
    }
    let labels: Vec<String> = pull
        .labels
        .iter()
        .filter(|l| matches!(profile.canonical(l), catalog::CARE | catalog::CARE_MERGE))
        .cloned()
        .collect();
    adapter
        .label_adder(repo, pull.number, &labels)
        .await
        .ok()
        .flatten()
        .filter(|login| !login.trim().is_empty())
}

/// [`screen`] for every open pull request of `repo` (the forge's list of open ones, so a closed
/// or merged pull request is never taken). The forge is asked once per responsible person of a
/// labelled pull request ([`answerable`]) for their permission; a failed answer refuses that
/// person's pull requests (no write access proven) and never the others. Pull requests without a
/// care label are left out.
pub async fn detect(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    pulls: &[PullStatus],
    profile: &Profile,
    own: Own<'_>,
) -> Vec<Verdict> {
    let mut rights: HashMap<String, Option<Permission>> = HashMap::new();
    let mut verdicts = Vec::new();
    for pull in pulls {
        if requested(&pull.labels, profile).is_none() {
            continue;
        }
        // Only a pull request that passes every other check costs a request.
        let permission = match screen(pull, Some(Permission::Write), profile, own) {
            Verdict::Accepted(_) => match answerable(adapter, repo, pull, profile).await {
                Some(person) => {
                    let login = person.to_ascii_lowercase();
                    if let Some(known) = rights.get(&login) {
                        *known
                    } else {
                        let known = adapter.user_permission(repo, &person).await.ok();
                        rights.insert(login, known);
                        known
                    }
                }
                None => None,
            },
            _ => None,
        };
        verdicts.push(screen(pull, permission, profile, own));
    }
    verdicts
}

/// The accepted orders of `verdicts`, by pull request number: the state a dispatcher keeps
/// between two detections.
#[must_use]
pub fn accepted(verdicts: &[Verdict]) -> BTreeMap<u64, CareOrder> {
    verdicts
        .iter()
        .filter_map(|v| match v {
            Verdict::Accepted(order) => Some((order.number, order.clone())),
            _ => None,
        })
        .collect()
}

/// Why Gitoodo stops looking after a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", content = "reason", rename_all = "snake_case")]
pub enum EndReason {
    /// The care label was removed (on the forge or in the app).
    Withdrawn,
    /// The label is still there, but the pull request no longer qualifies (made a draft again,
    /// the author lost write access).
    Refused(Refusal),
    /// It is no longer open (merged or closed).
    Closed,
}

/// One difference between two detections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    /// A new order: Gitoodo starts looking after the pull request.
    Started(CareOrder),
    /// The merge choice of a running order changed.
    MergeChanged { number: u64, merge_by: MergeBy },
    /// Gitoodo stops at once: running work on the pull request ends.
    Ended { number: u64, reason: EndReason },
}

/// What changed from the orders `before` to the detection `now` (the verdicts of [`detect`])
/// while `open` are the numbers of the repository's open pull requests, ordered by pull request
/// number. Detecting the same state again reports nothing, so an order starts once however often
/// it is seen; a removed and re-added label starts it anew.
#[must_use]
pub fn changes(before: &BTreeMap<u64, CareOrder>, now: &[Verdict], open: &[u64]) -> Vec<Change> {
    let mut seen: BTreeMap<u64, &Verdict> = BTreeMap::new();
    for verdict in now {
        match verdict {
            Verdict::Accepted(order) => seen.insert(order.number, verdict),
            Verdict::Refused { number, .. } => seen.insert(*number, verdict),
            Verdict::None => None,
        };
    }
    let mut out = Vec::new();
    for (number, old) in before {
        let ended = |reason| Change::Ended {
            number: *number,
            reason,
        };
        match seen.get(number) {
            Some(Verdict::Accepted(order)) if order.merge_by != old.merge_by => {
                out.push(Change::MergeChanged {
                    number: *number,
                    merge_by: order.merge_by,
                });
            }
            Some(Verdict::Accepted(_)) => {}
            Some(Verdict::Refused { reason, .. }) => out.push(ended(EndReason::Refused(*reason))),
            _ if !open.contains(number) => out.push(ended(EndReason::Closed)),
            _ => out.push(ended(EndReason::Withdrawn)),
        }
    }
    for (number, verdict) in &seen {
        if let Verdict::Accepted(order) = verdict
            && !before.contains_key(number)
        {
            out.push(Change::Started(order.clone()));
        }
    }
    out.sort_by_key(|c| match c {
        Change::Started(order) => order.number,
        Change::MergeChanged { number, .. } | Change::Ended { number, .. } => *number,
    });
    out
}

/// The labels the app changes on a pull request with labels `present` so its order becomes
/// `want`: `Some` hands it over (or changes the merge choice), `None` withdraws it. Every label
/// of the other choice (configured names and legacy aliases) goes, so the pull request carries
/// exactly the chosen order afterwards; nothing changes when it already does.
#[must_use]
pub fn label_change(present: &[String], want: Option<MergeBy>, profile: &Profile) -> LabelChange {
    let mut change = LabelChange::default();
    for choice in [MergeBy::Person, MergeBy::Gitoodo] {
        let canonical = choice.label();
        let set = profile.actual_names(canonical, present);
        if want == Some(choice) {
            if set.is_empty() {
                change.add.push(profile.name(canonical).to_owned());
            }
        } else {
            change.remove.extend(set.into_iter().map(str::to_owned));
        }
    }
    change.normalized()
}

/// Writes `change` ([`label_change`]) to pull request `number`: the app's handover, withdrawal
/// or merge choice. Adds first, so a merge choice never leaves the pull request without order in
/// between, then removes.
pub async fn set(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    change: &LabelChange,
) -> Result<(), ForgeError> {
    if !change.add.is_empty() {
        adapter
            .add_labels(repo, number, IssueKind::Pull, &change.add)
            .await?;
    }
    for label in &change.remove {
        adapter
            .remove_label(repo, number, IssueKind::Pull, label)
            .await?;
    }
    Ok(())
}

/// Where one pull request stands for the app's care controls (#2378): the order its labels carry,
/// whether Gitoodo takes it (or would take it once handed over), and whether the person looking
/// may change the order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CareState {
    /// Still open: a merged or closed pull request takes no order.
    pub open: bool,
    /// The order the labels carry; `None` while it is not handed over.
    pub order: Option<MergeBy>,
    /// Why Gitoodo does not take it, with or without a label; `None` while it does or would.
    pub refusal: Option<Refusal>,
    /// The person looking has write access, so the app offers handover, merge choice and
    /// withdrawal (a label the forge would let them set the same way).
    pub may_change: bool,
    /// The pull request's labels as the forge returned them (after a change: as written).
    pub labels: Vec<String>,
    /// The repository's name of the handover label ([`catalog::CARE`]), for the hint that a
    /// person can set the same order on the forge.
    pub care_label: String,
    /// What the dispatcher did with it as an orphaned pull request ([`orphan`]); filled by the
    /// app from the dispatcher's book, `None` here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orphan: Option<orphan::Mark>,
}

impl CareState {
    fn closed(profile: &Profile) -> Self {
        Self {
            open: false,
            order: None,
            refusal: None,
            may_change: false,
            labels: Vec::new(),
            care_label: profile.name(catalog::CARE).to_owned(),
            orphan: None,
        }
    }
}

/// Why Gitoodo does not (or would not) take `pull`, whose author holds `permission`: [`screen`]
/// as if the pull request carried a care label. `None` when it would be taken.
#[must_use]
pub fn assess(
    pull: &PullStatus,
    permission: Option<Permission>,
    profile: &Profile,
    own: Own<'_>,
) -> Option<Refusal> {
    let mut probe = pull.clone();
    if requested(&probe.labels, profile).is_none() {
        probe.labels.push(profile.name(catalog::CARE).to_owned());
    }
    match screen(&probe, permission, profile, own) {
        Verdict::Refused { reason, .. } => Some(reason),
        Verdict::Accepted(_) | Verdict::None => None,
    }
}

/// [`CareState`] of pull request `number` of `repo` as the account behind `adapter` sees it. The
/// responsible person's rights ([`answerable`]) are asked only when nothing else refuses it; the
/// viewer's rights once more unless the viewer is that person. A deleted author's pull request
/// without a care label is refused for nothing else: any writer may hand it over, and the
/// viewer's rights tell whether they may. A failed rights answer counts as no write access.
pub async fn state(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    profile: &Profile,
    own: Own<'_>,
) -> Result<CareState, ForgeError> {
    let pulls = adapter.open_pulls(repo).await?;
    let Some(pull) = pulls.into_iter().find(|p| p.number == number) else {
        return Ok(CareState::closed(profile));
    };
    let viewer = adapter.current_user().await?.login;
    let order = requested(&pull.labels, profile);
    let mut person_right = None;
    let mut person = None;
    let mut refusal = assess(&pull, Some(Permission::Write), profile, own);
    // A deleted author's pull request without a care label: any writer may hand it over, so only
    // the viewer's own right (`may_change`) tells whether they can.
    if refusal.is_none() && !(pull.author_gone && order.is_none()) {
        person = answerable(adapter, repo, &pull, profile).await;
        if let Some(login) = &person {
            person_right = adapter.user_permission(repo, login).await.ok();
        }
        refusal = assess(&pull, person_right, profile, own);
    }
    let viewer_right = match &person {
        Some(login) if viewer.eq_ignore_ascii_case(login) && person_right.is_some() => person_right,
        _ => adapter.user_permission(repo, &viewer).await.ok(),
    };
    Ok(CareState {
        open: true,
        order,
        refusal,
        may_change: viewer_right.is_some_and(Permission::trusted),
        labels: pull.labels,
        care_label: profile.name(catalog::CARE).to_owned(),
        orphan: None,
    })
}

/// Why the app's change of a care order was not written.
#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    #[error(transparent)]
    Forge(#[from] ForgeError),
    /// The pull request is no longer open.
    #[error("the pull request is no longer open")]
    NotOpen,
    /// The person has no write access to the repository.
    #[error("no write access to the repository")]
    NoWriteAccess,
    /// Gitoodo does not take it; only a withdrawal stays possible.
    #[error("Gitoodo does not take this pull request: {}", .0.as_str())]
    Refused(Refusal),
}

/// The app's handover (`Some`, with the merge choice) or withdrawal (`None`) of pull request
/// `number`: checks it as [`state`] does, then writes the labels of [`label_change`] through
/// [`set`], the same order a person sets with the label on the forge. A withdrawal is always
/// allowed to a person with write access, also for a pull request Gitoodo refuses. Returns the
/// state with the labels as written.
pub async fn change(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    want: Option<MergeBy>,
    profile: &Profile,
    own: Own<'_>,
) -> Result<CareState, ChangeError> {
    let now = state(adapter, repo, number, profile, own).await?;
    if !now.open {
        return Err(ChangeError::NotOpen);
    }
    if !now.may_change {
        return Err(ChangeError::NoWriteAccess);
    }
    if want.is_some()
        && let Some(reason) = now.refusal
    {
        return Err(ChangeError::Refused(reason));
    }
    let labels = label_change(&now.labels, want, profile);
    set(adapter, repo, number, &labels).await?;
    let mut written: Vec<String> = now
        .labels
        .into_iter()
        .filter(|l| !labels.remove.contains(l))
        .collect();
    written.extend(labels.add);
    Ok(CareState {
        order: requested(&written, profile),
        labels: written,
        ..now
    })
}

pub mod book;
pub mod orphan;

#[cfg(test)]
mod tests;
