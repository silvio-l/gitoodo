//! Release planning (spec 10, release management rules 2 and 6): which issues belong to which
//! release of a repository and how far they are.
//!
//! On the forge a release is a **milestone whose title is a version** ([`is_release_title`]);
//! sprints and other milestones are never releases. A repository can plan several releases at
//! once: the next one ([`next_release_milestone`]) and later ones. The label `release:next`
//! means "belongs in the next release" while that release has no version yet; once a release
//! milestone is next, the labelled issues move into it and lose the label ([`create_release`]
//! and the hygiene's milestone pass).
//!
//! Scope of the next release ([`scope`]): (1) the issues of the next release milestone, (2) the
//! `release:next` label (legacy `release:muss`, `release:now`, `release:blocker` read the same;
//! `release:später` means "not next"), (3) every dependency of such an issue, recursively (same
//! repository). Dependencies normally are members themselves: they join the release with the
//! issue that needs them ([`super::release_deps`], #1824); (3) covers the rest (one a person took
//! out). A later release is its milestone's issues ([`PlannedRelease`]). Closed issues
//! count, so a release keeps its finished work until it is completed, but only through the
//! milestone: a closed issue that kept `release:next` from an earlier release is out (#2670).
//! Release issues get the
//! score bonus (spec 7.1 item 4).
//!
//! Open `priority:p0` issues used to be part of the scope by a fixed rule. That is now the
//! assignment rule template "urgent issues join the next release" ([`super::assignment`], #1143),
//! on by default: the hygiene writes `release:next` or the next release milestone on them, and a
//! removal by hand sticks.
//!
//! The autopilot takes the next release first (release management rule 12): [`first_in_queue`]
//! is the scope plus the open issues of the next release milestone ([`next_release`]) and their
//! dependencies; the queue orders that group before every other issue, the score decides inside
//! each group.
//!
//! By hand (rule 6) the app creates a release with [`create_release`] and puts issues into a
//! chosen release, moves them between releases or takes them out with [`assign`]
//! ([`set_membership`] is its older "next release, in or out" form). It writes only
//! `release:next`, never a legacy name. A removal by hand sticks: the assignment rules notice it
//! on their next pass ([`super::assignment`]).

use super::catalog;
use super::config::RepoState;
use super::config::{Profile, ReleaseFocus};
use super::read_model::{IssueModel, ReadModel};
use futures_util::StreamExt;
use futures_util::stream::FuturesOrdered;

use crate::answer::{AnswerError, find_repo};
use crate::forge::ForgeAdapter;
use crate::forge::maintenance::{ManagedIssue, Milestone};
use crate::forge::release::is_release_title;
use crate::model::{IssueKind, Repo};
use crate::sync::SnapshotError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Legacy release labels that mean "not the next release". Read as such, never written; adding an
/// issue to the release removes them.
pub const LATER_LEGACY: [&str; 3] = ["release:später", "release:spaeter", "release:later"];

/// At most this many issues per membership change, so one click cannot flood the forge; the app
/// sends larger selections in batches of this size (`RELEASE_MEMBERSHIP_BATCH`, #1685).
pub const MAX_MEMBERSHIP: usize = 100;

/// Whether the canonical label puts an issue into the next release: `release:next` or one of its
/// legacy names (`release:muss`, `release:now`, `release:blocker`). Gitoodo reads the legacy names
/// and writes only `release:next`.
#[must_use]
pub fn is_next_label(canonical: &str) -> bool {
    canonical.eq_ignore_ascii_case(catalog::RELEASE_NEXT)
        || catalog::alias(canonical) == catalog::RELEASE_NEXT
}

/// Whether the label is a legacy "later" label ([`LATER_LEGACY`]).
#[must_use]
pub fn is_later_label(name: &str) -> bool {
    LATER_LEGACY.iter().any(|l| l.eq_ignore_ascii_case(name))
}

/// Why an issue is part of the release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// In the next release milestone.
    Milestone,
    /// Labelled `release:next` (or a legacy name of it) by the human, the app, the chat or an
    /// assignment rule.
    Label,
    /// Dependency (recursive) of a release issue.
    Dependency,
}

/// Progress of a release issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Open,
    InProgress,
    /// Closed after the worker's work was merged (completed lease in the ledger).
    Merged,
    /// Closed without a merged worker result (closed by hand, won't do).
    Closed,
}

/// One issue of an issue set, reduced to what the scope needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub number: u64,
    pub open: bool,
    /// Canonical label names.
    pub labels: BTreeSet<String>,
    /// Issues of the same repository this one depends on.
    pub dependencies: BTreeSet<u64>,
    /// The milestone the issue belongs to (its forge id), when it has one.
    pub milestone: Option<u64>,
}

/// The scope of the next release of one repository: issue number -> why it is included. `next`
/// is the next release milestone ([`next_release`]); its issues are in, open or closed.
///
/// A closed issue counts only through its milestone (#2670): `release:next` and a dependency
/// bring in open issues, and closed ones only while the next release has no milestone and they
/// have none either ([`counts_closed`]). So a closed issue that kept `release:next` from an
/// earlier release, or a finished dependency of another release, never inflates the count.
#[must_use]
pub fn scope(inputs: &[Input], next: Option<u64>) -> BTreeMap<u64, Reason> {
    let finished_elsewhere: BTreeSet<u64> = inputs
        .iter()
        .filter(|i| !i.open && !counts_closed(i, next))
        .map(|i| i.number)
        .collect();
    let mut members = BTreeMap::new();
    for input in inputs {
        if next.is_some() && input.milestone == next {
            members.insert(input.number, Reason::Milestone);
        } else if input.labels.iter().any(|l| is_next_label(l))
            && !finished_elsewhere.contains(&input.number)
        {
            members.insert(input.number, Reason::Label);
        }
    }
    let seeds: BTreeSet<u64> = members.keys().copied().collect();
    for dep in within(seeds, inputs, &finished_elsewhere) {
        members.entry(dep).or_insert(Reason::Dependency);
    }
    members
}

/// Whether the closed issue `input` belongs to the next release (`next`, its milestone): it is
/// in that milestone, or the next release has no milestone yet and the issue has none either
/// (then `release:next` alone names the release, and its finished work stays in it until the
/// release is completed). A closed issue in any other milestone finished another release.
fn counts_closed(input: &Input, next: Option<u64>) -> bool {
    match next {
        Some(_) => input.milestone == next,
        None => input.milestone.is_none(),
    }
}

/// For every dependency of `scope` ([`Reason::Dependency`]): the member it belongs to, the first
/// member (by number) whose dependency chain reaches it. Members themselves are not in the map.
#[must_use]
pub fn pulled_by(inputs: &[Input], scope: &BTreeMap<u64, Reason>) -> BTreeMap<u64, u64> {
    let by_number: BTreeMap<u64, &Input> = inputs.iter().map(|i| (i.number, i)).collect();
    let mut via = BTreeMap::new();
    let members = scope.iter().filter(|(_, r)| **r != Reason::Dependency);
    for (root, _) in members {
        let mut queue = vec![*root];
        while let Some(number) = queue.pop() {
            let Some(input) = by_number.get(&number) else {
                continue;
            };
            for dep in &input.dependencies {
                let pulled = scope.get(dep) == Some(&Reason::Dependency);
                if pulled && !via.contains_key(dep) {
                    via.insert(*dep, *root);
                    queue.push(*dep);
                }
            }
        }
    }
    via
}

/// Lists every item of one release below the item it is a dependency of (#1824): an item no
/// other item of the list depends on is at the top; every item its dependency chain reaches (in
/// `deps`, number -> dependencies) gets it as [`Item::via`], the lowest top first. Items of a
/// cycle without a top go below its lowest number. Items of another repository keep their `via`.
pub fn link(items: &mut [Item], deps: &BTreeMap<u64, BTreeSet<u64>>) {
    let own: BTreeSet<u64> = items
        .iter()
        .filter(|i| i.repo.is_none())
        .map(|i| i.number)
        .collect();
    let needed: BTreeSet<u64> = own
        .iter()
        .filter_map(|n| deps.get(n))
        .flatten()
        .filter(|d| own.contains(d))
        .copied()
        .collect();
    let mut via: BTreeMap<u64, Option<u64>> = BTreeMap::new();
    let walk = |top: u64, via: &mut BTreeMap<u64, Option<u64>>| {
        via.insert(top, None);
        let mut stack = vec![top];
        while let Some(number) = stack.pop() {
            for dep in deps.get(&number).into_iter().flatten().rev() {
                if own.contains(dep) && !via.contains_key(dep) {
                    via.insert(*dep, Some(top));
                    stack.push(*dep);
                }
            }
        }
    };
    for top in own.iter().filter(|n| !needed.contains(n)) {
        walk(*top, &mut via);
    }
    while let Some(top) = own.iter().find(|n| !via.contains_key(n)) {
        walk(*top, &mut via);
    }
    for item in items.iter_mut().filter(|i| i.repo.is_none()) {
        item.via = via.get(&item.number).copied().flatten();
    }
}

/// `seeds` and every issue of `inputs` they depend on, recursively.
fn with_dependencies(seeds: BTreeSet<u64>, inputs: &[Input]) -> BTreeSet<u64> {
    within(seeds, inputs, &BTreeSet::new())
}

/// [`with_dependencies`] without the issues of `other` and what only they lead to: an issue
/// another release holds is that release's business, and so are its dependencies.
fn within(seeds: BTreeSet<u64>, inputs: &[Input], other: &BTreeSet<u64>) -> BTreeSet<u64> {
    let by_number: BTreeMap<u64, &Input> = inputs.iter().map(|i| (i.number, i)).collect();
    let mut members: BTreeSet<u64> = seeds.into_iter().filter(|n| !other.contains(n)).collect();
    let mut queue: Vec<u64> = members.iter().copied().collect();
    while let Some(number) = queue.pop() {
        let Some(input) = by_number.get(&number) else {
            continue;
        };
        for dep in &input.dependencies {
            if by_number.contains_key(dep) && !other.contains(dep) && members.insert(*dep) {
                queue.push(*dep);
            }
        }
    }
    members
}

/// The issues of `inputs` that an open release other than the focused one holds (#1442): their
/// open release milestone (`open`) is not `focused`, or, without one, they carry a legacy "later"
/// label ([`LATER_LEGACY`], a later release) or `release:next` while the focus is not on the next
/// release (`next_label_in`). The milestone decides before
/// the label, like [`super::release_deps::rank_of`]. A milestone that is no open release
/// (a sprint, a closed one) puts an issue in no release.
fn in_other_release(
    inputs: &[Input],
    open: &[(u64, String)],
    focused: Option<u64>,
    next_label_in: bool,
) -> BTreeSet<u64> {
    inputs
        .iter()
        .filter(
            |i| match i.milestone.filter(|m| open.iter().any(|(id, _)| id == m)) {
                Some(m) => Some(m) != focused,
                None => {
                    i.labels.iter().any(|l| is_later_label(l))
                        || (!next_label_in && i.labels.iter().any(|l| is_next_label(l)))
                }
            },
        )
        .map(|i| i.number)
        .collect()
}

/// The open milestones of `milestones` that are releases: their title is a version
/// ([`is_release_title`]); sprints, themes and backlogs never are.
pub fn open_releases(milestones: &[Milestone]) -> impl Iterator<Item = &Milestone> {
    milestones
        .iter()
        .filter(|m| m.open && is_release_title(&m.title))
}

/// The next release milestone of a repository: the one rule the queue (release management rule
/// 12), the hygiene's milestone allocation, the adoption preview and the release view share, so
/// they never disagree. Among the [`open_releases`] the one that is due first, else the lowest
/// version, else the oldest ([`super::findings::planning_milestone`]). `Ok(None)` without an open
/// release milestone.
///
/// # Errors
/// Two release milestones tie on due date and version: the reason, so nobody guesses.
pub fn next_release_milestone(milestones: &[Milestone]) -> Result<Option<&Milestone>, String> {
    let releases: Vec<Milestone> = open_releases(milestones).cloned().collect();
    let Some(pick) = super::findings::planning_milestone(&releases)? else {
        return Ok(None);
    };
    Ok(open_releases(milestones).find(|m| m.id == pick.id && m.title == pick.title))
}

/// Today's date on this machine at `now`, for due dates (#1850): the system time zone, UTC when
/// it cannot be read. A due date is a calendar day, so "due today" means this machine's today.
#[must_use]
pub fn local_today(now: time::OffsetDateTime) -> time::Date {
    let offset = jiff::Timestamp::from_second(now.unix_timestamp())
        .ok()
        .map(|at| jiff::tz::TimeZone::system().to_offset(at).seconds())
        .and_then(|secs| time::UtcOffset::from_whole_seconds(secs).ok())
        .unwrap_or(time::UtcOffset::UTC);
    now.to_offset(offset).date()
}

/// Whole days from `today` until a `YYYY-MM-DD` due date (#1850): 0 due today, negative overdue,
/// `None` when the text is no calendar date.
#[must_use]
pub fn due_in_days(due: &str, today: time::Date) -> Option<i64> {
    let date = crate::reminder::deadline_end(due, time::UtcOffset::UTC)? - time::Duration::days(1);
    Some((date.date() - today).whole_days())
}

/// The due date of the next release milestone `next` among `milestones`, when it has one.
#[must_use]
pub fn next_due(milestones: &[Milestone], next: Option<u64>) -> Option<String> {
    let next = next?;
    milestones.iter().find(|m| m.id == next)?.due.clone()
}

/// The id of the next release milestone ([`next_release_milestone`]); `None` without one and on
/// a tie, so the queue never guesses (the findings name the tie).
#[must_use]
pub fn next_release(milestones: &[Milestone]) -> Option<u64> {
    next_release_milestone(milestones)
        .ok()
        .flatten()
        .map(|m| m.id)
}

/// The [`open_releases`] in planning order: the next release first ([`next_release`]), then
/// by due date, version and age, the order the releases come in.
#[must_use]
pub fn planning_order(milestones: &[Milestone]) -> Vec<&Milestone> {
    let next = next_release(milestones);
    let mut open: Vec<&Milestone> = open_releases(milestones).collect();
    open.sort_by_key(|m| (Some(m.id) != next, super::findings::rank(m)));
    open
}

/// The issues the autopilot takes first (release management rule 12): the release scope
/// ([`scope`]: `release:next`), the open issues of the next release milestone
/// `next` ([`next_release`]), and every issue they depend on. The queue orders this group before
/// all other issues; inside each group the score decides.
#[must_use]
pub fn first_in_queue(inputs: &[Input], next: Option<u64>) -> BTreeSet<u64> {
    with_dependencies(next_seeds(inputs, next), inputs)
}

/// The issues the next release names itself: the open issues with `release:next` or in its
/// milestone `next`; a closed issue's dependencies wait no more (also one that kept the label
/// from an earlier release, #2670).
fn next_seeds(inputs: &[Input], next: Option<u64>) -> BTreeSet<u64> {
    inputs
        .iter()
        .filter(|i| {
            i.open
                && ((next.is_some() && i.milestone == next)
                    || i.labels.iter().any(|l| is_next_label(l)))
        })
        .map(|i| i.number)
        .collect()
}

/// What the autopilot's release focus of one repository means now (#1442,
/// `docs/orchestrator/release.md`, "Release focus"). Only new worker starts follow it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Focus {
    /// The person's choice as stored.
    pub choice: ReleaseFocus,
    /// The autopilot starts new workers only on [`Self::issues`]; `false` with
    /// [`ReleaseFocus::All`] and while the repository has no release at all.
    pub active: bool,
    /// The release milestone worked on; `None` for "everything" and for a next release that has
    /// no version yet (`release:next` alone).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub release_id: Option<u64>,
    /// Its title (a version), when it has a milestone.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub title: Option<String>,
    /// The chosen release is no open release any more (closed, deleted or renamed to something
    /// that is no version), so the focus fell back to the next release.
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub fallback: bool,
    /// The milestones could not be read: a focused repository starts nothing until they are.
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub unknown: bool,
    /// Nothing in focus can start (its open issues are done, held, blocked, in progress or wait
    /// for a person) while ready issues wait outside it: none of them starts, so the autopilot
    /// starts nothing new in this repository until the release has a ready issue. Every active
    /// focus holds fully, the next release too (the user's rule, which replaced #1691's fallback
    /// to the issues in no release); set by the read model, which knows the readiness
    /// ([`Self::settle`]); never with [`Self::unknown`].
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub held: bool,
    /// The person allows the autopilot to take ready issues in no release while the focus is
    /// [`Self::held`] ([`super::config::RepoConfig::release_focus_overflow`]); off by default.
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub overflow_allowed: bool,
    /// Held, allowed, and ready issues in no release wait: those may start until the release has
    /// a ready issue again ([`Self::settle`]); never one of another release. [`Self::held`] keeps
    /// saying that nothing in the release can start.
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub overflow: bool,
    /// While [`Self::held`]: the ready `priority:p0`/`p1` issues without a milestone that wait,
    /// for the app to ask the person about them (into the release, or start without one).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub urgent: Vec<u64>,
    /// While [`Self::held`]: an issue the person let start without a release is ready.
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub admitted_ready: bool,
    /// The issues the person let start without a release ([`Self::admitting`]) and what they
    /// depend on.
    #[serde(skip)]
    pub admitted: BTreeSet<u64>,
    /// The open urgent issues without a milestone outside the focus, ready or not.
    #[serde(skip)]
    pub urgent_candidates: BTreeSet<u64>,
    /// The issues in focus, open or closed; empty unless [`Self::active`].
    #[serde(skip)]
    pub issues: BTreeSet<u64>,
    /// The issues another open release holds: they never start while the focus is active, not
    /// as a dependency either.
    #[serde(skip)]
    pub other_release: BTreeSet<u64>,
}

impl Focus {
    /// Whether a new worker may start on issue `number` of this repository: everything without
    /// an active focus; else only the issues in focus, or while [`Self::overflow`] the issues in
    /// no release too; never one of another release.
    #[must_use]
    pub fn admits(&self, number: u64) -> bool {
        !self.active
            || (!self.other_release.contains(&number)
                && (self.overflow
                    || self.issues.contains(&number)
                    || self.admitted.contains(&number)))
    }

    /// The focus with the issues of `inputs` the person let start without a release
    /// ([`super::config::RepoConfig::release_focus_admitted`]) and their dependencies, never one
    /// of another release; also notes which urgent issues the app may ask about.
    #[must_use]
    pub fn admitting(mut self, admitted: &[u64], inputs: &[Input]) -> Self {
        if !self.active || self.unknown {
            return self;
        }
        self.admitted = within(
            admitted.iter().copied().collect(),
            inputs,
            &self.other_release,
        );
        self.urgent_candidates = inputs
            .iter()
            .filter(|i| {
                i.open
                    && i.milestone.is_none()
                    && !self.issues.contains(&i.number)
                    && !self.other_release.contains(&i.number)
                    && super::catalog::issue_priority(i.labels.iter().map(String::as_str))
                        <= super::catalog::BUG_PRIORITY
            })
            .map(|i| i.number)
            .collect();
        self
    }

    /// Whether the worker of issue `number`, whose run ended, may start again (a restart, a
    /// resume, a continuation): it is a new start, so [`Self::admits`] decides, except that
    /// while the focus holds and the person allowed the issues in no release, such an issue in
    /// progress counts as let in although no issue in no release is ready
    /// ([`Self::overflow`] counts only ready ones). The read model marks every issue this
    /// leaves out `outside_focus`, which the dispatcher reads before each restart.
    #[must_use]
    pub fn admits_restart(&self, number: u64) -> bool {
        self.admits(number)
            || (self.held && self.overflow_allowed && !self.other_release.contains(&number))
    }

    /// The focus with [`Self::overflow_allowed`] set to `allowed` (the repository's option).
    #[must_use]
    pub fn allowing_overflow(mut self, allowed: bool) -> Self {
        self.overflow_allowed = allowed;
        self
    }

    /// [`Self::admits`], or `number` is among the issues in focus the last read model `noted`
    /// ([`super::Writer::note_focus`]: dependencies from comments, the forge and split parts)
    /// and no other release holds it now.
    #[must_use]
    pub fn admits_noted(&self, number: u64, noted: &BTreeSet<u64>) -> bool {
        self.admits(number) || (noted.contains(&number) && !self.other_release.contains(&number))
    }

    /// Settles [`Self::held`] and [`Self::overflow`] over the repository's open issues `ready`,
    /// `(number, ready)` with `ready` = the autopilot could start it apart from the focus: an
    /// active, readable focus with no ready issue of its own while any ready issue waits outside
    /// it is held. Without [`Self::overflow_allowed`] nothing outside starts; the flag only says
    /// why the repository stands still. With it, a held focus whose outside has a ready issue in
    /// no release overflows to those until the release has a ready issue again.
    /// Returns whether it is held now.
    pub fn settle(&mut self, ready: impl IntoIterator<Item = (u64, bool)>) -> bool {
        let (mut inside, mut outside, mut free) = (false, false, false);
        let (mut urgent, mut admitted) = (Vec::new(), false);
        for (number, ready) in ready {
            if ready {
                if self.issues.contains(&number) {
                    inside = true;
                } else {
                    outside = true;
                    free |= !self.other_release.contains(&number);
                    admitted |= self.admitted.contains(&number);
                    if self.urgent_candidates.contains(&number) {
                        urgent.push(number);
                    }
                }
            }
        }
        self.held = self.active && !self.unknown && !inside && outside;
        self.overflow = self.held && self.overflow_allowed && free;
        urgent.retain(|n| self.held && !self.admits(*n));
        urgent.sort_unstable();
        self.urgent = urgent;
        self.admitted_ready = self.held && admitted;
        self.held
    }
}

/// The open release milestones a focus can point at: `(id, title)` of [`open_releases`].
#[must_use]
pub fn release_ids(milestones: &[Milestone]) -> Vec<(u64, String)> {
    open_releases(milestones)
        .map(|m| (m.id, m.title.clone()))
        .collect()
}

/// The release focus `choice` of one repository (#1442) over its issues `inputs`, its next
/// release milestone `next` ([`next_release`]) and its open releases `open` ([`release_ids`]);
/// `open` is `None` when the milestones could not be read.
///
/// * [`ReleaseFocus::All`]: no limit.
/// * [`ReleaseFocus::Next`]: [`first_in_queue`], the next release and the issues in no release
///   it depends on. Without any release (no next release milestone and no issue with `release:next`) there
///   is nothing to focus on and the autopilot works on everything.
/// * [`ReleaseFocus::Release`]: the open issues of that milestone and the issues in no release
///   they depend on (the `release:next` issues too when it is the next one). A release that is not open any
///   more falls back to the next release ([`Focus::fallback`]); a rename keeps it, the focus
///   holds the id.
/// * An issue another open release holds ([`Focus::other_release`]) never starts while a
///   release is the focus: not as a dependency (the user's rule).
/// * Unreadable milestones with a focus other than "everything": active with no issue, so the
///   autopilot starts nothing rather than work outside the release ([`Focus::unknown`]).
#[must_use]
pub fn focus(
    choice: &ReleaseFocus,
    inputs: &[Input],
    next: Option<u64>,
    open: Option<&[(u64, String)]>,
) -> Focus {
    let base = Focus {
        choice: choice.clone(),
        ..Focus::default()
    };
    if matches!(choice, ReleaseFocus::All) {
        return base;
    }
    let Some(open) = open else {
        let (release_id, title) = match choice {
            ReleaseFocus::Release { id, title } => {
                (Some(*id), Some(title.clone()).filter(|t| !t.is_empty()))
            }
            _ => (None, None),
        };
        return Focus {
            active: true,
            unknown: true,
            release_id,
            title,
            ..base
        };
    };
    let title_of = |id: u64| open.iter().find(|(i, _)| *i == id).map(|(_, t)| t.clone());
    if let ReleaseFocus::Release { id, .. } = choice {
        match title_of(*id) {
            Some(title) if Some(*id) != next => {
                let seeds = inputs
                    .iter()
                    .filter(|i| i.open && i.milestone == Some(*id))
                    .map(|i| i.number)
                    .collect();
                let other_release = in_other_release(inputs, open, Some(*id), false);
                return Focus {
                    active: true,
                    release_id: Some(*id),
                    title: Some(title),
                    issues: within(seeds, inputs, &other_release),
                    other_release,
                    ..base
                };
            }
            Some(_) => {}
            None => {
                return Focus {
                    fallback: true,
                    ..next_focus(base, inputs, next, open)
                };
            }
        }
    }
    next_focus(base, inputs, next, open)
}

/// The focus on the next release ([`first_in_queue`] without the issues of another release);
/// inactive without any release.
fn next_focus(base: Focus, inputs: &[Input], next: Option<u64>, open: &[(u64, String)]) -> Focus {
    let labelled = inputs
        .iter()
        .any(|i| i.labels.iter().any(|l| is_next_label(l)));
    let title = next.and_then(|id| open.iter().find(|(i, _)| *i == id).map(|(_, t)| t.clone()));
    if title.is_none() && !labelled {
        return base;
    }
    let other_release = in_other_release(inputs, open, next, true);
    Focus {
        active: true,
        release_id: next.filter(|_| title.is_some()),
        title,
        issues: within(next_seeds(inputs, next), inputs, &other_release),
        other_release,
        ..base
    }
}

/// Open dependencies of `input` inside the same issue set: what still blocks it.
#[must_use]
pub fn blockers(input: &Input, inputs: &[Input]) -> Vec<u64> {
    if !input.open {
        return Vec::new();
    }
    input
        .dependencies
        .iter()
        .copied()
        .filter(|dep| inputs.iter().any(|i| i.number == *dep && i.open))
        .collect()
}

/// Progress of one issue. `working` = status label or lease holder; `merged` = closed with a
/// completed lease in the ledger.
#[must_use]
pub const fn state(open: bool, working: bool, merged: bool) -> State {
    match (open, working, merged) {
        (true, true, _) => State::InProgress,
        (true, false, _) => State::Open,
        (false, _, true) => State::Merged,
        (false, _, false) => State::Closed,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub number: u64,
    pub title: String,
    pub html_url: String,
    pub state: State,
    pub reason: Reason,
    /// Open issues of the same repository this one waits for (its open dependencies).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub blockers: Vec<u64>,
    /// Open blockers in a later release (its title) or outside every release (None).
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub late_blockers: BTreeMap<u64, Option<String>>,
    /// The issue of the same release it is a dependency of, so the release view lists it below
    /// that one ([`link`], #1824): the first issue (by number) at the top of its dependency
    /// chain. A [`Reason::Dependency`] item is not in the release itself (a person took it out,
    /// or it is in another repository) and still names the member that needs it (#1530).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub via: Option<u64>,
    /// A dependency in another repository (`owner/name`): shown under its member, never a member
    /// itself, and its release waits for it while it is open (#1824).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub repo: Option<String>,
    /// The issue's labels as the forge names them, so the release view can show, search and
    /// filter by priority and type and edit them in batches (#1707). Empty from older cores.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub labels: Vec<String>,
    /// Its place in the dispatcher's order of the repository's open issues, 0 first (#1716): the
    /// queue's first group, then the score, age and number, as the dispatcher picks (#962). The
    /// release view sorts by it. `None` for a closed issue and from older cores.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub queue: Option<u32>,
}

/// One open release of a repository: a milestone whose title is a version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedRelease {
    /// The milestone's forge id.
    pub id: u64,
    /// The milestone's title, a version.
    pub title: String,
    /// Due date as `YYYY-MM-DD`, when set.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub due: Option<String>,
    /// The next release ([`next_release_milestone`]).
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub next: bool,
    /// Its issues in the order of [`sort`]: for the next release the whole scope (the same as
    /// [`ReleaseModel::items`], with `release:next` and dependencies), for a later one the
    /// milestone's issues.
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub items: Vec<Item>,
    /// When it is likely done (#2671, [`super::release_forecast`]); `None` while nothing of it is
    /// open and from older cores.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub forecast: Option<super::release_forecast::Forecast>,
}

/// Records each out-of-order dependency's actual membership, ignoring pulled-in rows.
pub fn mark_late_blockers(model: &mut ReleaseModel) {
    let mut homes = BTreeMap::new();
    for item in &model.items {
        if item.repo.is_none() && item.reason != Reason::Dependency {
            homes.insert(item.number, (0, None));
        }
    }
    for (index, release) in model.releases.iter().enumerate().filter(|(_, r)| !r.next) {
        for item in &release.items {
            if item.repo.is_none() && item.reason != Reason::Dependency {
                homes.insert(item.number, (index + 1, Some(release.title.clone())));
            }
        }
    }
    let mark = |items: &mut [Item], rank| {
        for item in items
            .iter_mut()
            .filter(|i| i.repo.is_none() && i.reason != Reason::Dependency)
        {
            item.late_blockers = item
                .blockers
                .iter()
                .filter_map(|number| match homes.get(number) {
                    Some((at, _)) if *at <= rank => None,
                    home => Some((*number, home.and_then(|(_, title)| title.clone()))),
                })
                .collect();
        }
    };
    mark(&mut model.items, 0);
    for (index, release) in model.releases.iter_mut().enumerate() {
        mark(&mut release.items, if release.next { 0 } else { index + 1 });
    }
}

/// One closed release of a repository (#1419): the release view lists them on demand under
/// "N abgeschlossen", each with "Wieder öffnen".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedRelease {
    /// The milestone's forge id.
    pub id: u64,
    /// The milestone's title, a version.
    pub title: String,
    /// Due date as `YYYY-MM-DD`, when set.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub due: Option<String>,
}

/// The closed releases among `milestones` (closed, titled with a version), the highest version
/// first; GitLab group milestones stay out, as they are reopened in the group.
#[must_use]
pub fn closed_releases(milestones: &[Milestone]) -> Vec<ClosedRelease> {
    let mut closed: Vec<&Milestone> = milestones
        .iter()
        .filter(|m| !m.open && m.group_id.is_none() && is_release_title(&m.title))
        .collect();
    closed.sort_by_key(|m| {
        let rank = super::findings::rank(m);
        std::cmp::Reverse((rank.3, rank.4))
    });
    closed
        .into_iter()
        .map(|m| ClosedRelease {
            id: m.id,
            title: m.title.clone(),
            due: m.due.clone(),
        })
        .collect()
}

/// The release view of one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseModel {
    /// Release planning is switched on for this repository (`releases` in its config).
    pub enabled: bool,
    /// The next release's items: open first (by number), then in progress, merged and closed.
    pub items: Vec<Item>,
    /// The open releases, the next one first, then in planning order (due date, version). Empty
    /// while no milestone with a version is open; the next release is then `release:next` alone.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub releases: Vec<PlannedRelease>,
    /// The autopilot's release focus (#1442): which release it starts new workers on.
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub focus: Focus,
    /// The closed releases, highest version first ([`closed_releases`], #1419).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub closed: Vec<ClosedRelease>,
}

impl ReleaseModel {
    #[must_use]
    pub fn count(&self, state: State) -> usize {
        self.items.iter().filter(|i| i.state == state).count()
    }
}

/// Orders items: open, in progress, merged, closed; by number inside a state.
pub fn sort(items: &mut [Item]) {
    items.sort_by_key(|i| (i.state, i.number));
}

/// Answer of `gitoodo release`, the `release_status` Tauri command and the MCP tool.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseReport {
    #[serde(with = "time::serde::rfc3339::option")]
    pub polled_at: Option<time::OffsetDateTime>,
    pub repos: Vec<RepoRelease>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRelease {
    pub account_id: String,
    pub full_name: String,
    /// The repository's autopilot (`observed`: off). A repository without autopilot is listed
    /// like the others; the app leaves out what only an autopilot does (its release focus).
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub state: RepoState,
    pub release: ReleaseModel,
    /// The open issues of a repository read for the release view only
    /// ([`ReadModel::release_only`]): the board does not know them, so "Ohne Release" and
    /// "Issues hinzufügen" take them from here. `None` for the repositories of the board.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub issues: Option<Vec<IssueModel>>,
}

/// Release view of the read model; `repo` (`owner/name`) narrows it. Lists every repository
/// the model knows with release planning on, whether its autopilot is on, paused or off
/// ([`ReadModel::release_only`]); planning-off and switched-off repositories are left out.
#[must_use]
pub fn report(model: &ReadModel, repo: Option<&str>) -> ReleaseReport {
    let worked = model.repos.iter().map(|r| (r, false));
    // A repository in both (a moment after its autopilot was switched on) is the board's.
    let release_only = model
        .release_only
        .iter()
        .filter(|r| {
            !model
                .repos
                .iter()
                .any(|w| w.account_id == r.account_id && w.full_name == r.full_name)
        })
        .map(|r| (r, true));
    ReleaseReport {
        polled_at: model.polled_at,
        repos: worked
            .chain(release_only)
            .filter(|(r, _)| r.release.enabled)
            .filter(|(r, _)| repo.is_none_or(|name| r.full_name.eq_ignore_ascii_case(name)))
            .map(|(r, own)| RepoRelease {
                account_id: r.account_id.clone(),
                full_name: r.full_name.clone(),
                state: r.state,
                release: r.release.clone(),
                issues: own.then(|| r.issues.clone()),
            })
            .collect(),
    }
}

/// Plain text for the terminal.
#[must_use]
pub fn render(report: &ReleaseReport) -> String {
    if report.repos.is_empty() {
        return "no repository with release planning\n".to_owned();
    }
    let mut out = String::new();
    for repo in &report.repos {
        let r = &repo.release;
        let version = r
            .releases
            .iter()
            .find(|p| p.next)
            .map_or_else(String::new, |p| format!(" {}", p.title));
        out.push_str(&format!(
            "{}{version}: {} open, {} in progress, {} merged, {} closed\n",
            repo.full_name,
            r.count(State::Open),
            r.count(State::InProgress),
            r.count(State::Merged),
            r.count(State::Closed),
        ));
        for item in &r.items {
            let waits = if item.blockers.is_empty() {
                String::new()
            } else {
                let list: Vec<String> = item.blockers.iter().map(|n| format!("#{n}")).collect();
                format!(", waits for {}", list.join(", "))
            };
            out.push_str(&format!(
                "  #{} [{}] {} ({}{waits})\n",
                item.number,
                label(item.state),
                item.title,
                reason_label(item.reason)
            ));
        }
        for later in r.releases.iter().filter(|p| !p.next) {
            let open = later
                .items
                .iter()
                .filter(|i| matches!(i.state, State::Open | State::InProgress))
                .count();
            out.push_str(&format!(
                "  later: {} ({} issues, {open} open)\n",
                later.title,
                later.items.len()
            ));
        }
    }
    out
}

const fn label(state: State) -> &'static str {
    match state {
        State::Open => "open",
        State::InProgress => "in progress",
        State::Merged => "merged",
        State::Closed => "closed",
    }
}

const fn reason_label(reason: Reason) -> &'static str {
    match reason {
        Reason::Milestone => "milestone",
        Reason::Label => "release:next",
        Reason::Dependency => "dependency",
    }
}

/// The issues of one repository as scope inputs: canonical labels and dependencies written in the
/// body (same repository only).
#[must_use]
pub fn inputs_of(issues: &[ManagedIssue], repo: &Repo, profile: &Profile) -> Vec<Input> {
    issues
        .iter()
        .filter(|i| i.issue.kind == IssueKind::Issue)
        .map(|i| Input {
            number: i.issue.number,
            open: i.issue.open,
            labels: profile.labels(&i.issue.labels),
            dependencies: super::dependencies::references(&i.issue.body, repo)
                .into_iter()
                .filter(|(r, _)| *r == repo.full_name)
                .map(|(_, n)| n)
                .collect(),
            milestone: i.milestone,
        })
        .collect()
}

/// Why a release cannot be closed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CutRefused {
    /// Nothing is in the release.
    Empty,
    /// These members are still open.
    Open(Vec<u64>),
}

/// Which closed issues lose their release label when the next release is closed (`next` is its
/// milestone): every member that carries `release:next` (or a legacy name), in order. Milestone
/// members without it and dependencies need no write. Refused while a member is open or the
/// release is empty.
///
/// # Errors
/// [`CutRefused`] as above.
pub fn plan_cut(inputs: &[Input], next: Option<u64>) -> Result<Vec<u64>, CutRefused> {
    let members = scope(inputs, next);
    if members.is_empty() {
        return Err(CutRefused::Empty);
    }
    let open: Vec<u64> = inputs
        .iter()
        .filter(|i| i.open && members.contains_key(&i.number))
        .map(|i| i.number)
        .collect();
    if !open.is_empty() {
        return Err(CutRefused::Open(open));
    }
    // Every labelled member, also one in the milestone, and every closed issue without a
    // milestone that kept the label (closed before the hygiene moved it, #2670): a closed issue
    // keeping `release:next` would count in a later release without a milestone again.
    Ok(inputs
        .iter()
        .filter(|i| {
            members.contains_key(&i.number)
                || (!i.open && (i.milestone.is_none() || i.milestone == next))
        })
        .filter(|i| i.labels.iter().any(|l| is_next_label(l)))
        .map(|i| i.number)
        .collect())
}

/// The actual labels of an issue that put it into the release (the configured name of
/// `release:next` and its legacy names).
pub(super) fn next_labels(actual: &[String], profile: &Profile) -> Vec<String> {
    actual
        .iter()
        .filter(|l| is_next_label(profile.canonical(l)))
        .cloned()
        .collect()
}

/// The release milestone release planning works on, if one is clearly next.
pub(super) fn planned(milestones: &[Milestone]) -> Option<&Milestone> {
    next_release_milestone(milestones).ok().flatten()
}

pub(super) async fn forge<T>(
    adapter: &dyn ForgeAdapter,
    result: Result<T, crate::forge::ForgeError>,
) -> Result<T, AnswerError> {
    match result {
        Ok(value) => Ok(value),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Makes sure the repository has the `release:next` label (its configured name), so adding it to
/// an issue cannot fail on a repository that was never set up.
async fn ensure_label(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &Profile,
) -> Result<(), AnswerError> {
    let name = profile.name(catalog::RELEASE_NEXT);
    // A forge that cannot list labels gets the plain add; it reports a missing label itself.
    let Ok(held) = adapter.repo_labels(repo).await else {
        return Ok(());
    };
    if held.iter().any(|l| l.spec.name.eq_ignore_ascii_case(name)) {
        return Ok(());
    }
    let Some(spec) = profile.catalog().into_iter().find(|l| l.name == name) else {
        return Ok(());
    };
    let result = adapter.put_repo_label(repo, None, &spec).await;
    forge(adapter, result).await
}

/// Where [`assign`] puts issues (release management rule 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Destination {
    /// The next release: its milestone once it has a version, else `release:next`.
    Next,
    /// The open release milestone `id` (the next or a later release).
    Release { id: u64 },
    /// No release: out of `release:next` and out of its release milestone.
    None,
}

/// Puts the issues `numbers` of `full_name` into the release `to`, moves them there from
/// another release, or takes them out of every release (`Destination::None`). Into a release
/// milestone: sets the milestone and drops `release:next` and legacy "later" labels. Into the
/// next release without a version: adds `release:next` (the configured name, created on the
/// repository when missing), drops "later" labels and leaves a release milestone. Out: drops
/// `release:next` and its legacy names and leaves the release milestone. Sprints and other
/// milestones that are no release stay, except where a release milestone takes their place
/// (an issue has one milestone). Issues already where they should be and unknown numbers are
/// skipped. Returns the issues that changed.
///
/// Into a release, the open dependencies of the issues come along, transitively (#1824,
/// [`super::release_deps`]): one in that release or an earlier one stays, one in a later
/// release is pulled forward, one in no release joins; they are among the issues returned.
/// Into a later release, the open issues of earlier releases that wait for them go along,
/// transitively (#2046), so nothing is planned to ship before what it needs; they are returned
/// too. Taking issues out leaves their dependencies and the issues waiting for them where they
/// are (the release view marks the gap). A removal is noticed by the
/// assignment rules' next pass, so no rule puts the issue back (#1143). The open parts of a
/// split issue count as its dependencies when the adapter's account or one of `writers` (the
/// logins Gitoodo writes or wrote with) opened them (#2061).
///
/// # Errors
/// [`AnswerError::Invalid`] for no or too many issues or a release that is not open, else the
/// snapshot's categories.
pub async fn assign(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    full_name: &str,
    numbers: &[u64],
    to: Destination,
    writers: &[String],
    tag_prefix: &str,
) -> Result<Vec<u64>, AnswerError> {
    if numbers.is_empty() {
        return Err(AnswerError::Invalid("no issue given".into()));
    }
    if numbers.len() > MAX_MEMBERSHIP {
        return Err(AnswerError::Invalid(format!(
            "at most {MAX_MEMBERSHIP} issues at once"
        )));
    }
    let repo = find_repo(adapter, full_name).await?;
    let read = adapter.milestones(&repo).await;
    let milestones = forge(adapter, read).await?;
    let listed = adapter.managed_issues(&repo).await;
    let issues = forge(adapter, listed).await?;
    let published = super::published::published(adapter, &repo, tag_prefix, &milestones).await;
    assign_in(
        adapter,
        profile,
        &repo,
        &milestones,
        &published,
        None,
        (&issues, writers),
        numbers,
        to,
        &|| {},
    )
    .await
}

/// [`assign`] on what was read already, the issues with the `writers` whose split parts count.
/// `leaving` is a release milestone that is about to go ([`super::release_remove`]): it is no
/// destination, and "next" means the next release without it; its issues still count as in a
/// release.
#[expect(
    clippy::too_many_arguments,
    reason = "the reads of the caller are passed on piece by piece"
)]
pub(super) async fn assign_in(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    repo: &Repo,
    milestones: &[Milestone],
    published: &BTreeSet<u64>,
    leaving: Option<u64>,
    (issues, writers): (&[ManagedIssue], &[String]),
    numbers: &[u64],
    to: Destination,
    on_done: &(dyn Fn() + Sync),
) -> Result<Vec<u64>, AnswerError> {
    let remaining: Vec<Milestone> = milestones
        .iter()
        .filter(|m| Some(m.id) != leaving)
        .cloned()
        .collect();
    // The milestone the issues go to; `None` for "out" and for the next release without a
    // version (the label).
    let target = match to {
        Destination::Release { id } => {
            if !open_releases(&remaining).any(|m| m.id == id) {
                return Err(AnswerError::Invalid(
                    "this release is not open (or its title is no version)".into(),
                ));
            }
            Some(id)
        }
        Destination::Next => {
            planned(&super::published::upcoming(&remaining, published)).map(|m| m.id)
        }
        Destination::None => None,
    };
    let releases: BTreeSet<u64> = milestones
        .iter()
        .filter(|m| is_release_title(&m.title))
        .map(|m| m.id)
        .collect();
    let mut wanted: BTreeSet<u64> = numbers.iter().copied().collect();
    // Into a later release, the issues waiting for them go along (#2046); into a release, the
    // open dependencies come along (#1824); out, both stay.
    let (follows, joins) = moving_along(
        adapter,
        (profile, repo),
        &remaining,
        (issues, writers),
        &wanted,
        (to, target),
    )
    .await;
    wanted.extend(follows.iter().map(|f| f.number));
    wanted.extend(joins.iter().map(|j| j.number));
    let name = profile.name(catalog::RELEASE_NEXT).to_owned();
    let mut plans = Vec::new();
    for item in issues
        .iter()
        .filter(|i| i.issue.kind == IssueKind::Issue && wanted.contains(&i.issue.number))
    {
        let next = next_labels(&item.issue.labels, profile);
        let later: Vec<&String> = item
            .issue
            .labels
            .iter()
            .filter(|l| is_later_label(l))
            .collect();
        let in_release = item.milestone.is_some_and(|id| releases.contains(&id));
        let mut remove: Vec<String> = Vec::new();
        let mut milestone: Option<Option<u64>> = None;
        let mut add = false;
        match (to, target) {
            (Destination::None, _) => {
                remove.extend(next.iter().map(|l| (*l).clone()));
                if in_release {
                    milestone = Some(None);
                }
            }
            (_, Some(id)) => {
                remove.extend(next.iter().map(|l| (*l).clone()));
                remove.extend(later.iter().map(|l| (*l).clone()));
                if item.milestone != Some(id) {
                    milestone = Some(Some(id));
                }
            }
            (_, None) => {
                add = next.is_empty();
                remove.extend(later.iter().map(|l| (*l).clone()));
                if in_release {
                    milestone = Some(None);
                }
            }
        }
        if !add && remove.is_empty() && milestone.is_none() {
            continue;
        }
        plans.push(Plan {
            number: item.issue.number,
            milestone,
            add,
            remove,
        });
    }
    if plans.iter().any(|p| p.add) {
        ensure_label(adapter, repo, profile).await?;
    }
    // A few issues at once (#1512): one by one, a release with many issues took minutes.
    let mut waiting = plans.iter();
    let mut writes = FuturesOrdered::new();
    for plan in waiting.by_ref().take(PARALLEL_WRITES) {
        writes.push_back(write_plan(adapter, repo, &name, plan));
    }
    let mut changed = Vec::new();
    while let Some(done) = writes.next().await {
        changed.push(done?);
        on_done();
        if let Some(plan) = waiting.next() {
            writes.push_back(write_plan(adapter, repo, &name, plan));
        }
    }
    for follow in follows.iter().filter(|f| changed.contains(&f.number)) {
        tracing::info!(
            event = "release.dependent_followed",
            component = "release",
            repo = %repo.full_name,
            issue = follow.number,
            after = follow.after,
            "an issue followed the issue it waits for into a later release"
        );
    }
    for join in joins.iter().filter(|j| changed.contains(&j.number)) {
        tracing::info!(
            event = "release.dependency_joined",
            component = "release",
            repo = %repo.full_name,
            issue = join.number,
            via = join.via,
            pulled_forward = join.from.is_some(),
            "a dependency joined the release with the issue that needs it"
        );
    }
    Ok(changed)
}

/// What goes along when `wanted` goes into the release `to` ([`assign_in`],
/// [`super::release_deps`]): the issues of earlier releases that wait for them (#2046, only into a
/// later release) and the open dependencies of all of these (#1824); nothing for
/// [`Destination::None`]. `target` is the milestone of the destination (`None` for
/// `release:next`). The open split parts `writers` opened count as dependencies of their parent
/// (#2061).
async fn moving_along(
    adapter: &dyn ForgeAdapter,
    (profile, repo): (&Profile, &Repo),
    milestones: &[Milestone],
    (issues, writers): (&[ManagedIssue], &[String]),
    wanted: &BTreeSet<u64>,
    (to, target): (Destination, Option<u64>),
) -> (
    Vec<super::release_deps::Follow>,
    Vec<super::release_deps::Join>,
) {
    use super::release_deps::{following, joining, rank_of, ranks, reach};
    if to == Destination::None {
        return (Vec::new(), Vec::new());
    }
    let ranks = ranks(milestones);
    let rank = target.and_then(|id| ranks.get(&id).copied()).unwrap_or(0);
    let places: BTreeMap<u64, Option<usize>> = issues
        .iter()
        .map(|i| {
            let labels = i.issue.labels.iter().map(|l| profile.canonical(l));
            (i.issue.number, rank_of(i.milestone, labels, &ranks))
        })
        .collect();
    let rank_now = |n: u64| places.get(&n).copied().flatten();
    let parts = super::dep_graph::parts_by(adapter, issues, writers).await;
    // Only the open issues of earlier releases can wait for something that moves later.
    let earlier: BTreeSet<u64> = issues
        .iter()
        .filter(|i| i.issue.open && i.issue.kind == IssueKind::Issue)
        .map(|i| i.issue.number)
        .filter(|n| !wanted.contains(n) && rank_now(*n).is_some_and(|r| r < rank))
        .collect();
    let follows = if earlier.is_empty() {
        Vec::new()
    } else {
        let graph = reach(adapter, repo, issues, &earlier, &parts).await;
        following(&graph, &rank_now, wanted, rank)
    };
    let mut seeds = wanted.clone();
    seeds.extend(follows.iter().map(|f| f.number));
    let graph = reach(adapter, repo, issues, &seeds, &parts).await;
    let joins = joining(&graph, &rank_now, &seeds, rank);
    (follows, joins)
}

/// How many issues [`assign_in`] changes at once; low enough for every forge's write limits.
pub(super) const PARALLEL_WRITES: usize = 4;

/// What [`assign_in`] writes for one issue.
struct Plan {
    number: u64,
    milestone: Option<Option<u64>>,
    add: bool,
    remove: Vec<String>,
}

/// Writes one issue's [`Plan`]: its milestone, then the labels. Returns its number.
async fn write_plan(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    name: &str,
    plan: &Plan,
) -> Result<u64, AnswerError> {
    let number = plan.number;
    if let Some(target) = plan.milestone {
        let result = adapter.set_milestone(repo, number, target).await;
        forge(adapter, result).await?;
    }
    if plan.add {
        let result = adapter
            .add_labels(repo, number, IssueKind::Issue, &[name.to_owned()])
            .await;
        forge(adapter, result).await?;
    }
    for label in &plan.remove {
        let result = adapter
            .remove_label(repo, number, IssueKind::Issue, label)
            .await;
        forge(adapter, result).await?;
    }
    Ok(number)
}

/// Puts the issues `numbers` of `full_name` into the next release (`include`) or takes them out
/// of every release: [`assign`] with [`Destination::Next`] or [`Destination::None`]; `writers`
/// as there.
///
/// # Errors
/// As [`assign`].
pub async fn set_membership(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    full_name: &str,
    numbers: &[u64],
    include: bool,
    writers: &[String],
    tag_prefix: &str,
) -> Result<Vec<u64>, AnswerError> {
    let to = if include {
        Destination::Next
    } else {
        Destination::None
    };
    assign(
        adapter, profile, full_name, numbers, to, writers, tag_prefix,
    )
    .await
}

/// What creating a release did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// The new milestone's forge id.
    pub id: u64,
    pub title: String,
    /// It is the next release now.
    pub next: bool,
    /// Issues that moved from `release:next` into it (only when it is the next release).
    pub moved: Vec<u64>,
}

/// Why `title` cannot become a new release of a repository with `milestones`: blank, no version
/// (only milestones named with a version are releases) or the name of an existing milestone.
/// `None` when it can. Other open milestones, releases or sprints, never stand in the way:
/// several planned releases are normal.
#[must_use]
pub fn new_release_problem(title: &str, milestones: &[Milestone]) -> Option<String> {
    let title = title.trim();
    if title.is_empty() {
        return Some("the version is empty".into());
    }
    if !is_release_title(title) {
        return Some(format!(
            "\"{title}\" is no version; a release is a milestone named with a version, e.g. v1.4.0"
        ));
    }
    milestones
        .iter()
        .any(|m| m.title.trim().eq_ignore_ascii_case(title))
        .then(|| format!("a milestone called \"{title}\" exists already"))
}

/// What made Gitoodo create a release milestone (#1476). Releases never appear by themselves:
/// every creation goes back to one deliberate act of the person, and the log says which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// "Release anlegen …" next to a next release without a version, confirmed in its dialog.
    NextDialog,
    /// "Neues Release" of a repository, confirmed in its dialog.
    NewDialog,
    /// "Release abschließen" with "create the next release" ticked by the person.
    CutDialog,
    /// The person's "yes" to the milestone question on the forge (spec 5.4).
    ForgeAnswer,
}

impl Trigger {
    /// Stable name in the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NextDialog => "next_dialog",
            Self::NewDialog => "new_dialog",
            Self::CutDialog => "cut_dialog",
            Self::ForgeAnswer => "forge_answer",
        }
    }
}

/// Logs that the milestone `title` of `repo` was created, with what made it (an audit event, so
/// it cannot be filtered away; `docs/logging.md`).
pub fn log_created(repo: &str, title: &str, trigger: Trigger) {
    tracing::info!(
        target: crate::logging::AUDIT_TARGET,
        event = "release.milestone_created",
        repo = %repo,
        title = %title,
        trigger = trigger.as_str(),
        "release milestone created"
    );
}

/// Creates the release `title` of `full_name`: an open milestone named with a version. When it
/// is the next release then (release management rule 2), the issues with `release:next` and no
/// milestone move into it and lose the label, open and closed. Only ever called for a deliberate
/// act of the person, named by `trigger`; no read path and no view calls it (#1476).
///
/// # Errors
/// [`AnswerError::Invalid`] as [`new_release_problem`] says, else the snapshot's categories.
pub async fn create_release(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    full_name: &str,
    title: &str,
    trigger: Trigger,
    tag_prefix: &str,
) -> Result<Created, AnswerError> {
    let title = title.trim();
    let repo = find_repo(adapter, full_name).await?;
    let read = adapter.milestones(&repo).await;
    let before = forge(adapter, read).await?;
    if let Some(problem) = new_release_problem(title, &before) {
        return Err(AnswerError::Invalid(problem));
    }
    let result = adapter.create_milestone(&repo, title).await;
    forge(adapter, result).await?;
    log_created(&repo.full_name, title, trigger);
    let read = adapter.milestones(&repo).await;
    let milestones = forge(adapter, read).await?;
    let Some(made) = milestones
        .iter()
        .find(|m| m.open && m.title.trim() == title && !before.iter().any(|b| b.id == m.id))
    else {
        return Err(AnswerError::Invalid(
            "the forge does not list the new milestone yet; reload in a moment".into(),
        ));
    };
    let upcoming = super::published::upcoming_of(adapter, &repo, tag_prefix, &milestones).await;
    let next = planned(&upcoming).is_some_and(|m| m.id == made.id);
    let mut moved = Vec::new();
    if next {
        let listed = adapter.managed_issues(&repo).await;
        let issues = forge(adapter, listed).await?;
        for item in issues
            .iter()
            .filter(|i| i.issue.kind == IssueKind::Issue && i.milestone.is_none())
        {
            let labels = next_labels(&item.issue.labels, profile);
            if labels.is_empty() {
                continue;
            }
            let number = item.issue.number;
            let result = adapter.set_milestone(&repo, number, Some(made.id)).await;
            forge(adapter, result).await?;
            for label in &labels {
                let result = adapter
                    .remove_label(&repo, number, IssueKind::Issue, label)
                    .await;
                forge(adapter, result).await?;
            }
            moved.push(number);
        }
    }
    Ok(Created {
        id: made.id,
        title: made.title.clone(),
        next,
        moved,
    })
}

/// What closing a release did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CutOutcome {
    /// Closed issues that lost `release:next`.
    pub unlabelled: Vec<u64>,
    /// The milestone that was closed, if any.
    pub milestone_closed: Option<String>,
    /// The milestone stayed open because open issues outside the release are still in it.
    pub milestone_kept: Option<String>,
    /// The release created as the next one, if asked for.
    pub started: Option<String>,
}

/// Closes the finished next release of `full_name` (the one the release view shows, without the
/// releases tagged with `tag_prefix` already): removes `release:next` (and its legacy names)
/// from the closed members, closes its milestone when `close_milestone` is set and no other open
/// issue is in it, and with `next` creates the next release ([`create_release`]). Never tags,
/// never publishes: that is the release's completion with its automations (#1145).
///
/// # Errors
/// [`AnswerError::Invalid`] while a member is still open, the release is empty or `next` cannot
/// be a new release ([`new_release_problem`]), else the snapshot's categories. Nothing is
/// written then.
pub async fn cut(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    full_name: &str,
    tag_prefix: &str,
    close_milestone: bool,
    next: Option<&str>,
) -> Result<CutOutcome, AnswerError> {
    let repo = find_repo(adapter, full_name).await?;
    let listed = adapter.managed_issues(&repo).await;
    let issues = forge(adapter, listed).await?;
    let read = adapter.milestones(&repo).await;
    let milestones = forge(adapter, read).await?;
    // The release the view shows as next: one whose version is tagged is published already and
    // never the one to close (#3020).
    // Read fresh, not from the ten-minute cache of the claims: closing is a deliberate step.
    let tags = adapter.tag_names(&repo).await.unwrap_or_default();
    let published = super::published::tagged_releases(&tags, tag_prefix, &milestones);
    let upcoming = super::published::upcoming(&milestones, &published);
    let current = planned(&upcoming).map(|m| m.id);
    let unlabel = match plan_cut(&inputs_of(&issues, &repo, profile), current) {
        Ok(numbers) => numbers,
        Err(CutRefused::Empty) => {
            return Err(AnswerError::Invalid("the release is empty".into()));
        }
        Err(CutRefused::Open(open)) => {
            return Err(AnswerError::Invalid(format!(
                "{} issues of the release are still open",
                open.len()
            )));
        }
    };
    let next = next.map(str::trim).filter(|t| !t.is_empty());
    if let Some(title) = next
        && let Some(problem) = new_release_problem(title, &milestones)
    {
        return Err(AnswerError::Invalid(problem));
    }
    let mut outcome = CutOutcome::default();
    for number in unlabel {
        let Some(item) = issues.iter().find(|i| i.issue.number == number) else {
            continue;
        };
        for label in next_labels(&item.issue.labels, profile) {
            let result = adapter
                .remove_label(&repo, number, IssueKind::Issue, &label)
                .await;
            forge(adapter, result).await?;
        }
        outcome.unlabelled.push(number);
    }
    if close_milestone && let Some(m) = planned(&upcoming) {
        if issues
            .iter()
            .any(|i| i.issue.open && i.milestone == Some(m.id))
        {
            outcome.milestone_kept = Some(m.title.clone());
        } else {
            let result = adapter.close_milestone(&repo, m.id).await;
            forge(adapter, result).await?;
            outcome.milestone_closed = Some(m.title.clone());
        }
    }
    if let Some(title) = next {
        let created = create_release(
            adapter,
            profile,
            full_name,
            title,
            Trigger::CutDialog,
            tag_prefix,
        )
        .await?;
        outcome.started = Some(created.title);
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_until_a_due_date() {
        let today = time::macros::date!(2026 - 11 - 23);
        for (due, want) in [
            ("2026-11-23", Some(0)),
            ("2026-11-24", Some(1)),
            ("2026-12-23", Some(30)),
            ("2026-11-20", Some(-3)),
            ("2027-01-01", Some(39)),
            ("2026-02-30", None),
            ("soon", None),
        ] {
            assert_eq!(due_in_days(due, today), want, "{due}");
        }
        let milestone = |id: u64, due: Option<&str>| Milestone {
            id,
            title: format!("v{id}"),
            open: true,
            due: due.map(str::to_owned),
            description: String::new(),
            group_id: None,
        };
        let list = [milestone(1, Some("2026-11-30")), milestone(2, None)];
        assert_eq!(next_due(&list, Some(1)).as_deref(), Some("2026-11-30"));
        assert_eq!(next_due(&list, Some(2)), None);
        assert_eq!(next_due(&list, None), None);
    }

    fn input(number: u64, open: bool, labels: &[&str], deps: &[u64]) -> Input {
        Input {
            number,
            open,
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            dependencies: deps.iter().copied().collect(),
            milestone: None,
        }
    }

    #[test]
    fn scope_table() {
        type Case<'a> = (&'a str, Vec<Input>, Vec<(u64, Reason)>);
        let cases: Vec<Case> = vec![
            (
                "no labels is backlog",
                vec![input(1, true, &[], &[])],
                vec![],
            ),
            (
                "release:next",
                vec![input(1, true, &["release:next"], &[])],
                vec![(1, Reason::Label)],
            ),
            (
                "a priority alone is no scope (the urgent rule writes the release, #1143)",
                vec![
                    input(1, true, &["priority:p0"], &[]),
                    input(2, true, &["priority:p1"], &[]),
                ],
                vec![],
            ),
            (
                "label wins over p0",
                vec![input(1, true, &["release:next", "priority:p0"], &[])],
                vec![(1, Reason::Label)],
            ),
            (
                "legacy release:muss, now and blocker read as next",
                vec![
                    input(1, true, &["release:muss"], &[]),
                    input(2, false, &["Release:Now"], &[]),
                    input(3, true, &["release:blocker"], &[]),
                ],
                vec![(1, Reason::Label), (2, Reason::Label), (3, Reason::Label)],
            ),
            (
                "legacy release:später is not next",
                vec![
                    input(1, true, &["release:später"], &[]),
                    input(2, true, &["release:spaeter", "kind/bug"], &[]),
                ],
                vec![],
            ),
            (
                "a dependency marked later still ships with its dependent",
                vec![
                    input(1, true, &["release:muss"], &[2]),
                    input(2, true, &["release:später"], &[]),
                ],
                vec![(1, Reason::Label), (2, Reason::Dependency)],
            ),
            (
                "a closed p0 issue without the label has left the release",
                vec![
                    input(1, false, &["priority:p0"], &[]),
                    input(2, false, &["priority:p0", "release:next"], &[]),
                ],
                vec![(2, Reason::Label)],
            ),
            (
                "dependencies are recursive, closed ones count",
                vec![
                    input(1, true, &["release:next"], &[2]),
                    input(2, true, &[], &[3]),
                    input(3, false, &[], &[]),
                    input(4, true, &[], &[]),
                ],
                vec![
                    (1, Reason::Label),
                    (2, Reason::Dependency),
                    (3, Reason::Dependency),
                ],
            ),
            (
                "dependent of a release issue is not included",
                vec![
                    input(1, true, &["release:next"], &[]),
                    input(2, true, &[], &[1]),
                ],
                vec![(1, Reason::Label)],
            ),
            (
                "unknown dependency is ignored, cycle terminates",
                vec![
                    input(1, true, &["release:next"], &[2, 99]),
                    input(2, true, &[], &[1]),
                ],
                vec![(1, Reason::Label), (2, Reason::Dependency)],
            ),
        ];
        for (name, inputs, want) in cases {
            let got: Vec<(u64, Reason)> = scope(&inputs, None).into_iter().collect();
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn release_items_go_below_the_top_of_their_dependency_chain() {
        let item = |number: u64, repo: Option<&str>, via: Option<u64>| Item {
            number,
            title: String::new(),
            html_url: String::new(),
            state: State::Open,
            reason: if repo.is_some() {
                Reason::Dependency
            } else {
                Reason::Milestone
            },
            blockers: Vec::new(),
            late_blockers: Default::default(),
            via,
            repo: repo.map(str::to_owned),
            labels: Vec::new(),
            queue: None,
        };
        // 1 -> 2 -> 3, 4 -> 3 (3 goes to the lower top), 5 <-> 6 (a cycle without a top),
        // 7 alone; 8 of another repository keeps its member.
        let deps: BTreeMap<u64, BTreeSet<u64>> = [
            (1, [2].into()),
            (2, [3].into()),
            (4, [3, 99].into()),
            (5, [6].into()),
            (6, [5].into()),
        ]
        .into();
        let mut items: Vec<Item> = [1, 2, 3, 4, 5, 6, 7]
            .into_iter()
            .map(|n| item(n, None, Some(42)))
            .chain([item(8, Some("owner/lib"), Some(4))])
            .collect();
        link(&mut items, &deps);
        let via: Vec<(u64, Option<u64>)> = items.iter().map(|i| (i.number, i.via)).collect();
        assert_eq!(
            via,
            [
                (1, None),
                (2, Some(1)),
                (3, Some(1)),
                (4, None),
                (5, None),
                (6, Some(5)),
                (7, None),
                (8, Some(4)),
            ]
        );
    }

    #[test]
    fn a_pulled_in_issue_belongs_to_the_first_member_that_reaches_it() {
        // #494 is a member with two sub-tasks, one of them with a blocker of its own; #7 is a
        // member that also needs #12. #30 is a member and stays one, even as a dependency.
        let inputs = vec![
            input(494, true, &["release:next"], &[10, 11, 30]),
            input(10, true, &[], &[]),
            input(11, true, &[], &[12]),
            input(12, true, &[], &[]),
            input(7, true, &["release:next"], &[12]),
            input(30, true, &["release:next"], &[]),
            input(99, true, &[], &[]),
        ];
        let scope = scope(&inputs, None);
        let via = pulled_by(&inputs, &scope);
        assert_eq!(
            via.into_iter().collect::<Vec<_>>(),
            vec![(10, 494), (11, 494), (12, 7)]
        );
    }

    #[test]
    fn state_table() {
        let cases = [
            ("open", (true, false, false), State::Open),
            ("working", (true, true, false), State::InProgress),
            ("open ignores merged flag", (true, false, true), State::Open),
            (
                "closed with completed lease",
                (false, false, true),
                State::Merged,
            ),
            ("closed by hand", (false, false, false), State::Closed),
            (
                "closed with stale working label",
                (false, true, false),
                State::Closed,
            ),
        ];
        for (name, (open, working, merged), want) in cases {
            assert_eq!(state(open, working, merged), want, "{name}");
        }
    }

    #[test]
    fn report_filters_and_renders() {
        use super::super::config::RepoState;
        use super::super::read_model::RepoModel;
        let repo = |name: &str, enabled: bool, items: Vec<Item>| RepoModel {
            account_id: "a".to_owned(),
            full_name: name.to_owned(),
            state: RepoState::Active,
            issues: Vec::new(),
            release: ReleaseModel {
                enabled,
                items,
                releases: Vec::new(),
                focus: Default::default(),
                closed: Vec::new(),
            },
            findings: Vec::new(),
            poll_error: None,
            poll_problem: None,
            polled_at: None,
        };
        let item = |number, state| Item {
            number,
            title: format!("t{number}"),
            html_url: String::new(),
            state,
            reason: Reason::Label,
            blockers: Vec::new(),
            late_blockers: Default::default(),
            via: None,
            repo: None,
            labels: Vec::new(),
            queue: None,
        };
        let mut items = vec![
            item(3, State::Merged),
            item(2, State::Open),
            item(1, State::InProgress),
        ];
        sort(&mut items);
        assert_eq!(
            items.iter().map(|i| i.number).collect::<Vec<_>>(),
            [2, 1, 3]
        );
        let model = ReadModel {
            release_only: Vec::new(),
            polled_at: None,
            repos: vec![
                repo("o/on", true, items),
                repo("o/off", false, vec![item(9, State::Open)]),
            ],
        };
        let all = report(&model, None);
        assert_eq!(all.repos.len(), 1, "planning-off repo is left out");
        assert!(report(&model, Some("O/ON")).repos.len() == 1);
        assert!(report(&model, Some("o/other")).repos.is_empty());
        let text = render(&all);
        assert!(text.starts_with("o/on: 1 open, 1 in progress, 1 merged, 0 closed"));
        assert!(text.contains("#3 [merged] t3 (release:next)"));
    }

    /// Every repository the sidebar lists has its place in the release view, also one without
    /// autopilot (read for the release view only): with its state, so the app leaves out the
    /// autopilot's controls, and with its open issues, which the board does not have.
    #[test]
    fn a_repo_without_autopilot_is_listed_with_its_state_and_issues() {
        use super::super::read_model::RepoModel;
        let repo = |name: &str, state: RepoState, enabled: bool| RepoModel {
            account_id: "a".to_owned(),
            full_name: name.to_owned(),
            state,
            issues: Vec::new(),
            release: ReleaseModel {
                enabled,
                ..ReleaseModel::default()
            },
            findings: Vec::new(),
            poll_error: None,
            poll_problem: None,
            polled_at: None,
        };
        let mut off = repo("o/votepit", RepoState::Observed, true);
        let loose: IssueModel = serde_json::from_value(serde_json::json!({
            "number": 4,
            "title": "Loose",
            "html_url": "https://forge.example/o/votepit/issues/4",
            "labels": [],
            "readiness": "needs-approval",
            "dependencies": [],
            "cycle": false,
            "score": 0,
        }))
        .unwrap();
        off.issues.push(loose);
        let model = ReadModel {
            polled_at: None,
            repos: vec![
                repo("o/paused", RepoState::Paused, true),
                repo("o/active", RepoState::Active, true),
            ],
            release_only: vec![
                off,
                // Planning switched off in its settings: still left out.
                repo("o/no-planning", RepoState::Observed, false),
                // Also on the board (autopilot just switched on): listed once, as the board's.
                repo("o/active", RepoState::Observed, true),
            ],
        };
        let all = report(&model, None);
        let names: Vec<(&str, RepoState)> = all
            .repos
            .iter()
            .map(|r| (r.full_name.as_str(), r.state))
            .collect();
        assert_eq!(
            names,
            [
                ("o/paused", RepoState::Paused),
                ("o/active", RepoState::Active),
                ("o/votepit", RepoState::Observed),
            ]
        );
        assert_eq!(all.repos[0].issues, None, "the board has its issues");
        let issues = all.repos[2].issues.as_deref().unwrap_or_default();
        assert_eq!(issues.iter().map(|i| i.number).collect::<Vec<_>>(), [4]);
        assert_eq!(report(&model, Some("o/VOTEPIT")).repos.len(), 1);
        // Older apps read the report without the new fields.
        let json = serde_json::to_value(&all).unwrap();
        assert_eq!(json["repos"][2]["state"], "observed");
        assert!(json["repos"][0].get("issues").is_none());
    }

    #[test]
    fn labels_read_legacy_names() {
        for name in [
            "release:next",
            "Release:Next",
            "release:muss",
            "release:now",
        ] {
            assert!(is_next_label(name), "{name}");
        }
        for name in ["release:später", "release:later", "priority:p0", "release"] {
            assert!(!is_next_label(name), "{name}");
        }
        assert!(is_later_label("Release:Später"));
        assert!(!is_later_label("release:muss"));
    }

    #[test]
    fn blockers_are_open_dependencies() {
        let inputs = vec![
            input(1, true, &["release:next"], &[2, 3, 99]),
            input(2, true, &[], &[]),
            input(3, false, &[], &[]),
        ];
        assert_eq!(blockers(&inputs[0], &inputs), [2]);
        assert!(blockers(&inputs[1], &inputs).is_empty());
        let closed = input(4, false, &[], &[2]);
        assert!(
            blockers(&closed, &inputs).is_empty(),
            "a closed issue waits for nothing"
        );
    }

    #[test]
    fn cut_table() {
        type Case<'a> = (&'a str, Vec<Input>, Result<Vec<u64>, CutRefused>);
        let cases: Vec<Case> = vec![
            (
                "empty release",
                vec![input(1, true, &[], &[])],
                Err(CutRefused::Empty),
            ),
            (
                "an open member refuses",
                vec![
                    input(1, false, &["release:next"], &[2]),
                    input(2, true, &[], &[]),
                    input(3, true, &["release:next"], &[]),
                ],
                Err(CutRefused::Open(vec![2, 3])),
            ),
            (
                "closed label members lose the label, dependencies need no write",
                vec![
                    input(1, false, &["release:next"], &[2]),
                    input(2, false, &[], &[]),
                    input(3, false, &["release:muss"], &[]),
                    input(4, true, &["release:später"], &[]),
                    input(5, true, &[], &[]),
                ],
                Ok(vec![1, 3]),
            ),
            (
                "a closed p0 issue is no reason to wait",
                vec![
                    input(1, false, &["release:next"], &[]),
                    input(2, false, &["priority:p0"], &[]),
                ],
                Ok(vec![1]),
            ),
        ];
        for (name, inputs, want) in cases {
            assert_eq!(plan_cut(&inputs, None), want, "{name}");
        }
    }

    fn milestone(id: u64, title: &str, open: bool, due: Option<&str>) -> Milestone {
        Milestone {
            id,
            title: title.into(),
            open,
            due: due.map(str::to_owned),
            ..Milestone::default()
        }
    }

    #[test]
    fn closed_releases_list_versions_highest_first() {
        let all = vec![
            milestone(1, "v1.9.0", false, Some("2026-10-01")),
            milestone(2, "v1.10.0", false, None),
            milestone(3, "Sprint 4", false, None),
            milestone(4, "v2.0.0", true, None),
            Milestone {
                group_id: Some(7),
                ..milestone(5, "v3.0.0", false, None)
            },
        ];
        let closed = closed_releases(&all);
        let titles: Vec<&str> = closed.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["v1.10.0", "v1.9.0"]);
        assert_eq!(closed[1].due.as_deref(), Some("2026-10-01"));
    }

    #[test]
    fn next_release_table() {
        type Case<'a> = (&'a str, Vec<Milestone>, Option<u64>);
        let cases: Vec<Case> = vec![
            ("no milestone", vec![], None),
            (
                "a sprint is no release",
                vec![milestone(1, "Sprint 12", true, Some("2026-11-01"))],
                None,
            ),
            (
                "a closed release is not next",
                vec![milestone(1, "v1.0", false, None)],
                None,
            ),
            (
                "the lowest version wins without due dates",
                vec![
                    milestone(1, "v1.10", true, None),
                    milestone(2, "v1.9", true, None),
                    milestone(3, "v2.0", true, None),
                ],
                Some(2),
            ),
            (
                "an earlier sprint does not push the release aside",
                vec![
                    milestone(1, "Sprint 12", true, Some("2026-11-01")),
                    milestone(2, "v2.0", true, Some("2026-12-01")),
                ],
                Some(2),
            ),
            (
                "the earliest due date wins",
                vec![
                    milestone(1, "1.2", true, Some("2026-12-20")),
                    milestone(2, "Release 1.3", true, Some("2026-12-01")),
                ],
                Some(2),
            ),
            (
                "a tie is not guessed",
                vec![
                    milestone(1, "v1.2", true, None),
                    milestone(2, "1.2", true, None),
                ],
                None,
            ),
        ];
        for (name, milestones, want) in cases {
            assert_eq!(next_release(&milestones), want, "{name}");
        }
    }

    #[test]
    fn first_in_queue_table() {
        let mut in_next = input(1, true, &[], &[3]);
        in_next.milestone = Some(7);
        let mut in_later = input(2, true, &[], &[]);
        in_later.milestone = Some(8);
        let mut closed = input(5, false, &[], &[6]);
        closed.milestone = Some(7);
        let inputs = vec![
            in_next,
            in_later,
            input(3, true, &[], &[]),
            input(4, true, &["release:next"], &[]),
            closed,
            input(6, true, &[], &[]),
            input(9, true, &["priority:p0"], &[]),
            input(10, true, &[], &[]),
        ];
        let numbers = |set: BTreeSet<u64>| set.into_iter().collect::<Vec<_>>();
        // Milestone 7 is next: its open issue and that issue's dependency, plus the scope.
        // A priority alone is not first: the urgent rule writes the release first (#1143).
        assert_eq!(numbers(first_in_queue(&inputs, Some(7))), [1, 3, 4]);
        // Without a next release milestone only the scope counts (`release:next` alone).
        assert_eq!(numbers(first_in_queue(&inputs, None)), [4]);
        assert!(first_in_queue(&[], Some(7)).is_empty(), "an empty release");
    }

    /// The release focus (#1442) over a repository with the next release 7 (`v1.5.5`) and a
    /// later release 8 (`v1.6.0`).
    #[test]
    fn focus_table() {
        let at = |mut i: Input, milestone: u64| {
            i.milestone = Some(milestone);
            i
        };
        let inputs = vec![
            // In the next release, waits for #3 (no release) which waits for #11.
            at(input(1, true, &[], &[3]), 7),
            at(input(2, true, &[], &[12]), 8),
            input(3, true, &[], &[11]),
            input(4, true, &["release:next"], &[]),
            input(5, true, &[], &[]),
            input(11, true, &[], &[]),
            input(12, true, &[], &[]),
            // A closed issue of the later release: its dependency waits no more.
            at(input(13, false, &[], &[5]), 8),
        ];
        let open = vec![(7, "v1.5.5".to_owned()), (8, "v1.6.0".to_owned())];
        let numbers = |f: &Focus| f.issues.iter().copied().collect::<Vec<_>>();
        let release = |id: u64, title: &str| ReleaseFocus::Release {
            id,
            title: title.to_owned(),
        };

        // Everything: nothing is limited.
        let all = focus(&ReleaseFocus::All, &inputs, Some(7), Some(&open));
        assert!(!all.active && all.admits(5));

        // The next release with the label and every dependency, recursively, also one outside
        // every release (#3, #11).
        let next = focus(&ReleaseFocus::Next, &inputs, Some(7), Some(&open));
        assert!(next.active);
        assert_eq!(
            (next.release_id, next.title.as_deref()),
            (Some(7), Some("v1.5.5"))
        );
        assert_eq!(numbers(&next), [1, 3, 4, 11]);
        assert!(next.admits(11) && !next.admits(5) && !next.admits(2));

        // A later release: its open issues and their dependencies, not the label.
        let later = focus(&release(8, "v1.6.0"), &inputs, Some(7), Some(&open));
        assert_eq!((later.release_id, later.fallback), (Some(8), false));
        assert_eq!(numbers(&later), [2, 12]);

        // Chosen release that is the next one: the same as the next release.
        let same = focus(&release(7, "v1.5.5"), &inputs, Some(7), Some(&open));
        assert_eq!(numbers(&same), numbers(&next));

        // Renamed on the forge: the id holds, the title follows the forge.
        let renamed = vec![(7, "v1.5.5".to_owned()), (8, "v1.7.0".to_owned())];
        let kept = focus(&release(8, "v1.6.0"), &inputs, Some(7), Some(&renamed));
        assert_eq!(
            (kept.title.as_deref(), kept.fallback),
            (Some("v1.7.0"), false)
        );

        // Closed, deleted or renamed to no version (not among the open releases): falls back to
        // the next release and says so.
        let gone = focus(&release(9, "v2.0.0"), &inputs, Some(7), Some(&open));
        assert!(gone.fallback && gone.active);
        assert_eq!(numbers(&gone), numbers(&next));

        // No release at all: nothing to focus on, the autopilot works on everything.
        let plain: Vec<Input> = vec![input(5, true, &[], &[]), input(6, true, &[], &[])];
        let none = focus(&ReleaseFocus::Next, &plain, None, Some(&[]));
        assert!(!none.active && none.admits(6));
        // A chosen release that is gone in a repository without releases: everything again.
        let gone_none = focus(&release(9, "v2.0.0"), &plain, None, Some(&[]));
        assert!(gone_none.fallback && !gone_none.active);

        // `release:next` without a milestone (every forge, no milestone needed).
        let label_only = focus(&ReleaseFocus::Next, &inputs, None, Some(&[]));
        assert!(label_only.active && label_only.release_id.is_none());
        assert_eq!(numbers(&label_only), [4]);

        // A finished next release: active with nothing open, so nothing new starts.
        let done = vec![at(input(1, false, &[], &[]), 7), input(5, true, &[], &[])];
        let finished = focus(&ReleaseFocus::Next, &done, Some(7), Some(&open));
        assert!(finished.active && !finished.admits(5));

        // Milestones not readable: fail closed, the chosen title stays for the app.
        let unknown = focus(&release(8, "v1.6.0"), &inputs, Some(7), None);
        assert!(unknown.active && unknown.unknown && !unknown.admits(2));
        assert_eq!(unknown.title.as_deref(), Some("v1.6.0"));
        let unknown_all = focus(&ReleaseFocus::All, &inputs, None, None);
        assert!(!unknown_all.active, "everything needs no milestones");
    }

    /// The user's rule (#1442): with a release chosen, an issue another release holds never
    /// starts, not as a dependency (nor what only it leads to) and not while the focus holds.
    #[test]
    fn an_issue_of_another_release_is_never_in_focus() {
        let at = |mut i: Input, milestone: u64| {
            i.milestone = Some(milestone);
            i
        };
        let inputs = vec![
            // v1.5.5 waits for #2 (v1.6.0), which waits for #3 (no release); and for #4.
            at(input(1, true, &[], &[2, 4]), 7),
            at(input(2, true, &[], &[3]), 8),
            input(3, true, &[], &[]),
            input(4, true, &[], &[]),
            // `release:next` without a milestone: the next release.
            input(5, true, &["release:next"], &[]),
            // A label beside a later milestone: the milestone decides.
            at(input(6, true, &["release:next"], &[]), 8),
            // A milestone that is no release (a sprint): in no release.
            at(input(9, true, &[], &[]), 20),
            input(10, true, &[], &[]),
            // A legacy "later" label: a later release, also as a dependency.
            input(11, true, &["release:später"], &[]),
            at(input(12, true, &[], &[11]), 7),
        ];
        let open = vec![(7, "v1.5.5".to_owned()), (8, "v1.6.0".to_owned())];
        let next = focus(&ReleaseFocus::Next, &inputs, Some(7), Some(&open));
        assert_eq!(
            next.issues.iter().copied().collect::<Vec<_>>(),
            [1, 4, 5, 12]
        );
        assert_eq!(
            next.other_release.iter().copied().collect::<Vec<_>>(),
            [2, 6, 11]
        );
        assert!(!next.admits(2) && !next.admits(3) && !next.admits(6));

        // Nothing in the next release can start: it holds, nothing outside starts (the user's
        // rule; #1691's fallback to the issues in no release is gone).
        let mut held = next.clone();
        assert!(held.settle([(1, false), (2, true), (10, true)]));
        assert!(held.held && !held.admits(10) && !held.admits(3) && !held.admits(9));
        // Only issues of another release are ready: held too, none of them starts.
        let mut other = next.clone();
        assert!(other.settle([(1, false), (2, true), (6, true)]));
        assert!(!other.admits(2) && !other.admits(6));
        // A ready issue of its own: not held, and only the focus starts.
        let mut moving = next.clone();
        assert!(!moving.settle([(1, true), (10, true)]));
        assert!(moving.admits(1) && !moving.admits(10));
        // What the last read model noted never brings one of another release in.
        let noted: BTreeSet<u64> = [2, 3].into();
        assert!(!next.admits_noted(2, &noted) && next.admits_noted(3, &noted));

        // A later release chosen: the next release's label is another release.
        let later = focus(
            &ReleaseFocus::Release {
                id: 8,
                title: "v1.6.0".into(),
            },
            &inputs,
            Some(7),
            Some(&open),
        );
        assert_eq!(later.issues.iter().copied().collect::<Vec<_>>(), [2, 3, 6]);
        assert!(!later.admits(1) && !later.admits(5));
        let mut held = later.clone();
        assert!(held.settle([(2, false), (10, true)]));
        assert!(held.held && !held.admits(10));
        // A chosen release that closed fell back to the next one, which holds the same way.
        let gone = focus(
            &ReleaseFocus::Release {
                id: 99,
                title: "v1.4".into(),
            },
            &inputs,
            Some(7),
            Some(&open),
        );
        assert!(gone.fallback);
        let mut gone_held = gone.clone();
        assert!(gone_held.settle([(1, false), (10, true)]) && !gone_held.admits(10));
    }

    /// The person's option (off by default): while the focus holds, the ready issues in no
    /// release may start, never one of another release; once an issue of the release is ready
    /// again, only the release starts. Unreadable milestones still start nothing.
    #[test]
    fn the_overflow_option_lets_issues_in_no_release_go_while_the_focus_holds() {
        let at = |mut i: Input, milestone: u64| {
            i.milestone = Some(milestone);
            i
        };
        let inputs = vec![
            at(input(1, true, &[], &[]), 7),
            at(input(2, true, &[], &[]), 8),
            input(3, true, &[], &[]),
            input(4, true, &["release:später"], &[]),
        ];
        let open = vec![(7, "v1.5.5".to_owned()), (8, "v1.6.0".to_owned())];
        let strict = focus(&ReleaseFocus::Next, &inputs, Some(7), Some(&open));
        assert!(!strict.overflow_allowed);
        let allowed = strict.clone().allowing_overflow(true);

        // Off: held, nothing outside starts.
        let mut off = strict.clone();
        assert!(off.settle([(1, false), (2, true), (3, true), (4, true)]));
        assert!(!off.overflow && !off.admits(3) && !off.admits(2));

        // On: held all the same, and the issue in no release may start; the other release's
        // issues (by milestone or the legacy label) never.
        let mut on = allowed.clone();
        assert!(on.settle([(1, false), (2, true), (3, true), (4, true)]));
        assert!(on.held && on.overflow);
        assert!(on.admits(3) && on.admits(1));
        assert!(!on.admits(2) && !on.admits(4));
        assert!(!on.admits_noted(2, &[2].into()));

        // Only the other release has ready issues: held, nothing to overflow to.
        let mut other = allowed.clone();
        assert!(other.settle([(1, false), (2, true), (4, true)]));
        assert!(!other.overflow && !other.admits(3) && !other.admits(2));

        // An issue of the release is ready again: back to the release only.
        let mut back = on.clone();
        assert!(!back.settle([(1, true), (3, true)]));
        assert!(!back.held && !back.overflow);
        assert!(back.admits(1) && !back.admits(3));

        // Unreadable milestones never overflow.
        let mut unknown =
            focus(&ReleaseFocus::Next, &inputs, Some(7), None).allowing_overflow(true);
        assert!(!unknown.settle([(3, true)]));
        assert!(!unknown.overflow && !unknown.admits(3));

        // "All issues": the option means nothing, everything starts anyway.
        let mut all =
            focus(&ReleaseFocus::All, &inputs, Some(7), Some(&open)).allowing_overflow(true);
        assert!(!all.settle([(2, true), (3, true)]));
        assert!(!all.overflow && all.admits(2) && all.admits(3));

        // The flags reach the app only when set.
        let json = serde_json::to_string(&on).unwrap();
        assert!(json.contains(r#""overflow_allowed":true"#) && json.contains(r#""overflow":true"#));
        assert!(!serde_json::to_string(&off).unwrap().contains("overflow"));
    }

    /// whispaste #1843: a restart is a new start. Outside the focus it is not let in; with the
    /// overflow option an issue in no release in progress is let in while the focus holds, also
    /// when no issue in no release is ready (then the focus does not overflow); never one of
    /// another release, and not once the release has a ready issue again.
    #[test]
    fn a_restart_passes_the_focus_like_a_start() {
        let at = |mut i: Input, milestone: u64| {
            i.milestone = Some(milestone);
            i
        };
        let inputs = vec![
            at(input(1, true, &[], &[]), 7),
            at(input(2, true, &[], &[]), 8),
            input(3, true, &[], &[]),
        ];
        let open = vec![(7, "v1.5.5".to_owned()), (8, "v1.6.0".to_owned())];
        let strict = focus(&ReleaseFocus::Next, &inputs, Some(7), Some(&open));

        // Strict: held or not, only the release's issues start again.
        let mut held = strict.clone();
        assert!(held.settle([(1, false), (2, true), (3, false)]));
        assert!(held.admits_restart(1));
        assert!(!held.admits_restart(3) && !held.admits_restart(2));
        let mut moving = strict.clone();
        assert!(!moving.settle([(1, true), (3, false)]));
        assert!(moving.admits_restart(1) && !moving.admits_restart(3));

        // With the option: #3 (in progress, nothing in no release ready) starts again while
        // the focus holds; the other release's #2 never; not once the release moves again.
        let mut on = strict.clone().allowing_overflow(true);
        assert!(on.settle([(1, false), (2, true), (3, false)]));
        assert!(!on.overflow && !on.admits(3));
        assert!(on.admits_restart(3) && on.admits_restart(1));
        assert!(!on.admits_restart(2));
        let mut back = strict.allowing_overflow(true);
        assert!(!back.settle([(1, true), (3, false)]));
        assert!(!back.admits_restart(3));

        // "All issues": everything.
        let all = focus(&ReleaseFocus::All, &inputs, Some(7), Some(&open));
        assert!(all.admits_restart(2) && all.admits_restart(3));
    }

    #[test]
    fn a_stored_focus_reads_back_and_old_configs_load() {
        for (focus, json) in [
            (ReleaseFocus::Next, r#"{"kind":"next"}"#),
            (ReleaseFocus::All, r#"{"kind":"all"}"#),
            (
                ReleaseFocus::Release {
                    id: 8,
                    title: "v1.6.0".into(),
                },
                r#"{"kind":"release","id":8,"title":"v1.6.0"}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&focus).unwrap(), json);
            assert_eq!(serde_json::from_str::<ReleaseFocus>(json).unwrap(), focus);
        }
        let old: super::super::config::RepoConfig =
            serde_json::from_str(r#"{"account_id":"a","full_name":"o/r"}"#).unwrap();
        assert_eq!(
            old.release_focus,
            ReleaseFocus::Next,
            "configs from before #1442"
        );
        assert!(
            !serde_json::to_string(&old)
                .unwrap()
                .contains("release_focus"),
            "the default is not written"
        );
        let mut config = super::super::config::Config::default();
        config.set_release_focus(
            "a",
            "o/r",
            ReleaseFocus::Release {
                id: 8,
                title: format!("  {}  ", "v".repeat(300)),
            },
        );
        let ReleaseFocus::Release { title, .. } = config.release_focus("a", "o/r") else {
            panic!("stored");
        };
        assert_eq!(title.chars().count(), 200);
        config.set_release_focus("a", "o/r", ReleaseFocus::All);
        assert_eq!(config.release_focus("a", "o/r"), ReleaseFocus::All);
        assert_eq!(config.release_focus("a", "x/y"), ReleaseFocus::Next);

        // The overflow option: off for old configs and unknown repos, written only when on.
        assert!(!old.release_focus_overflow);
        assert!(!config.release_focus_overflow("a", "o/r"));
        assert!(!config.release_focus_overflow("a", "x/y"));
        config.set_release_focus_overflow("a", "o/r", true);
        assert!(config.release_focus_overflow("a", "o/r"));
        let written = serde_json::to_string(&config.repos[0]).unwrap();
        assert!(
            written.contains(r#""release_focus_overflow":true"#),
            "{written}"
        );
        config.set_release_focus_overflow("a", "o/r", false);
        assert!(
            !serde_json::to_string(&config.repos[0])
                .unwrap()
                .contains("release_focus_overflow")
        );
        // Switching it off for a repo without an entry writes none.
        config.set_release_focus_overflow("a", "n/e", false);
        assert!(config.repos.iter().all(|r| r.full_name != "n/e"));
        config.set_release_focus_overflow("a", "n/e", true);
        assert!(config.release_focus_overflow("a", "n/e"));
    }

    #[test]
    fn the_next_milestone_is_the_scope_with_the_label() {
        let at = |mut i: Input, milestone: u64| {
            i.milestone = Some(milestone);
            i
        };
        let inputs = vec![
            at(input(1, true, &[], &[3]), 7),
            at(input(2, false, &[], &[]), 7),
            input(3, true, &[], &[]),
            input(4, true, &["release:next"], &[]),
            at(input(5, true, &[], &[]), 8),
            at(input(6, true, &["release:next"], &[]), 7),
        ];
        let got: Vec<(u64, Reason)> = scope(&inputs, Some(7)).into_iter().collect();
        assert_eq!(
            got,
            [
                (1, Reason::Milestone),
                (2, Reason::Milestone),
                (3, Reason::Dependency),
                (4, Reason::Label),
                (6, Reason::Milestone),
            ],
            "open and closed milestone issues, the label, dependencies; a later release is out"
        );
        assert_eq!(
            plan_cut(&inputs, Some(7)),
            Err(CutRefused::Open(vec![1, 3, 4, 6]))
        );
        let done: Vec<Input> = inputs
            .iter()
            .cloned()
            .map(|mut i| {
                i.open = false;
                i
            })
            .collect();
        assert_eq!(
            plan_cut(&done, Some(7)),
            Ok(vec![4, 6]),
            "only labelled members need a write"
        );
    }

    #[test]
    fn closed_issues_count_only_through_their_milestone() {
        // #2670: the next release is milestone 12 (whispaste 1.6.0); earlier releases were
        // milestones 3 and 5 and left `release:next` on some of their closed issues.
        let at = |mut i: Input, milestone: u64| {
            i.milestone = Some(milestone);
            i
        };
        let inputs = vec![
            at(input(1, true, &[], &[]), 12),
            at(input(2, false, &[], &[]), 12),
            at(input(3, false, &["release:next"], &[]), 12),
            at(input(4, false, &["release:next"], &[]), 3),
            at(input(5, false, &["release:next"], &[]), 5),
            input(6, false, &["release:next"], &[]),
            input(7, true, &["release:next"], &[8, 9, 10]),
            at(input(8, false, &[], &[]), 3),
            input(9, false, &[], &[]),
            input(10, true, &[], &[]),
            at(input(11, false, &["release:next"], &[13]), 3),
            input(13, true, &[], &[]),
        ];
        let got: Vec<(u64, Reason)> = scope(&inputs, Some(12)).into_iter().collect();
        assert_eq!(
            got,
            [
                (1, Reason::Milestone),
                (2, Reason::Milestone),
                (3, Reason::Milestone),
                (7, Reason::Label),
                (10, Reason::Dependency),
            ],
            "closed issues of other milestones, closed ones without a milestone and what only \
             they lead to stay out; open labelled issues and open dependencies are in"
        );
        // The same issues without a release milestone: `release:next` alone is the release, and
        // its finished work without a milestone stays in; closed ones of milestones are out.
        let got: Vec<(u64, Reason)> = scope(&inputs, None).into_iter().collect();
        assert_eq!(
            got,
            [
                (6, Reason::Label),
                (7, Reason::Label),
                (9, Reason::Dependency),
                (10, Reason::Dependency),
            ]
        );
        // The queue's first group never starts from a closed leftover's dependencies.
        assert_eq!(
            first_in_queue(&inputs, Some(12)),
            [1, 7, 8, 9, 10].into(),
            "the open members and every dependency they wait on"
        );
        assert!(!first_in_queue(&inputs, Some(12)).contains(&13));
    }

    #[test]
    fn a_cut_clears_leftover_labels_without_a_milestone() {
        let at = |mut i: Input, milestone: u64| {
            i.milestone = Some(milestone);
            i
        };
        let inputs = vec![
            at(input(1, false, &["release:next"], &[]), 7),
            at(input(2, false, &[], &[]), 7),
            input(3, false, &["release:next"], &[]),
            at(input(4, false, &["release:next"], &[]), 3),
        ];
        assert_eq!(
            scope(&inputs, Some(7)).keys().copied().collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(
            plan_cut(&inputs, Some(7)),
            Ok(vec![1, 3]),
            "the leftover without a milestone loses the label too; one of an old milestone \
             counts nowhere and stays untouched"
        );
    }

    #[test]
    fn a_new_release_needs_a_free_version() {
        let open = [
            milestone(1, "v1.4.0", true, None),
            milestone(2, "Sprint 12", true, None),
            milestone(3, "v1.3.0", false, None),
        ];
        assert_eq!(new_release_problem("v1.5.0", &open), None, "others open");
        assert_eq!(new_release_problem(" 2.0 ", &open), None);
        for refused in ["", "  ", "Sprint 13", "next", "V1.4.0", "v1.3.0"] {
            assert!(new_release_problem(refused, &open).is_some(), "{refused:?}");
        }
    }
}
