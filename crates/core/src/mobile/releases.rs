//! Releases and the overview on the phone (#2060). `releases` shows, for every repository the
//! desktop's release tab lists (with or without autopilot, #2282), its next release with its
//! progress (done, open, in progress, waiting for you) and
//! its issues: their state, the issues they wait for and blockers that sit in another release.
//! `overview` is the desktop's overview page in short: the running workers, the computer's state,
//! each release's progress and what the releases finished.
//!
//! Everything here is built from what the desktop already reads, the classifier's read model
//! (its release view, `orchestration::release`), the dispatcher's workers and the status page the
//! window publishes ([`super::status`]), so the phone never reads the forge itself. The views
//! carry numbers, titles, versions and states only: no body, no comment, no token.

use super::orchestrator::Sources;
use super::status::{DesktopStatus, StatusWorker, SummaryKind, running_workers, status_version};
use crate::orchestration::config::RepoState;
use crate::orchestration::read_model::{IssueModel, Readiness};
use crate::orchestration::release::{self, Item, Reason, State};
use serde::Serialize;

/// The most issues one repository's release lists; the rest is counted in `more`. A release of
/// the desktop holds a few dozen at most, so this only bounds a fault.
pub const ITEM_LIMIT: usize = 150;

/// How many finished issues the overview names.
pub const DONE_LIMIT: usize = 6;

/// `releases`: the current release of every repository the desktop's release tab lists, with or
/// without autopilot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleasesView {
    /// `false` in direct mode: no release planning runs, `repos` is empty.
    pub orchestrator: bool,
    /// The classifier answered: without it nothing is known, which is not "no release".
    pub classifier: bool,
    pub repos: Vec<RepoRelease>,
}

/// One repository's current release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoRelease {
    pub account: String,
    pub repo: String,
    /// The next release's version; `None` while no milestone with a version is open (the release
    /// is then the `release:next` issues alone).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its due date, `YYYY-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    pub progress: Progress,
    /// Waiting for you first, then in progress, open and finished; by number within each.
    pub items: Vec<ReleaseRow>,
    /// Issues left out beyond [`ITEM_LIMIT`].
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

/// A release's progress over its members (an issue it only shows, a dependency in another
/// repository or one taken out, never counts), as the desktop's release view counts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// Merged or closed.
    pub done: usize,
    /// Open and neither worked on nor waiting for you.
    pub open: usize,
    /// A worker has it, or its pull request waits for checks or the merge.
    pub working: usize,
    /// It waits for a person: a question, a clarification or an approval.
    pub waiting: usize,
    pub total: usize,
}

/// One issue of a release as the phone lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseRow {
    pub number: u64,
    pub title: String,
    pub state: RowState,
    /// Not a member: a dependency of `via` that is in another repository (`repo`) or was taken
    /// out of the release; listed, never counted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
    /// Open issues of the same repository it waits for ("wartet auf #N").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waits_for: Vec<u64>,
    /// Of those, the ones in a later release or in none: the release waits for work planned
    /// elsewhere.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<Blocker>,
    /// The member it is a dependency of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<u64>,
    /// A dependency in another repository (`owner/name`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}

/// A blocker outside the release: its number and the release it is in, `None` for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Blocker {
    pub number: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

/// Where an issue of a release stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowState {
    /// It waits for a person (`needs-human`, a clarification or an approval).
    Waiting,
    /// A worker has it, or its pull request waits.
    Working,
    Open,
    /// Closed with a merged result.
    Merged,
    /// Closed without one.
    Closed,
}

impl RowState {
    const fn finished(self) -> bool {
        matches!(self, Self::Merged | Self::Closed)
    }
}

const fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Whether an open issue waits for a person rather than for the autopilot.
const fn waits_for_you(readiness: Readiness) -> bool {
    matches!(
        readiness,
        Readiness::NeedsHuman | Readiness::NeedsClarification | Readiness::NeedsApproval
    )
}

fn row(item: &Item, issues: &[IssueModel]) -> ReleaseRow {
    let waiting = item.repo.is_none()
        && issues
            .iter()
            .find(|i| i.number == item.number)
            .is_some_and(|i| waits_for_you(i.readiness));
    let state = match item.state {
        State::Merged => RowState::Merged,
        State::Closed => RowState::Closed,
        _ if waiting => RowState::Waiting,
        State::InProgress => RowState::Working,
        State::Open => RowState::Open,
    };
    ReleaseRow {
        number: item.number,
        title: item.title.clone(),
        state,
        outside: item.reason == Reason::Dependency,
        waits_for: item.blockers.clone(),
        elsewhere: item
            .late_blockers
            .iter()
            .map(|(number, release)| Blocker {
                number: *number,
                release: release.clone(),
            })
            .collect(),
        via: item.via,
        repo: item.repo.clone(),
    }
}

fn progress(rows: &[ReleaseRow]) -> Progress {
    let mut p = Progress::default();
    for row in rows.iter().filter(|r| !r.outside) {
        p.total += 1;
        match row.state {
            RowState::Merged | RowState::Closed => p.done += 1,
            RowState::Waiting => p.waiting += 1,
            RowState::Working => p.working += 1,
            RowState::Open => p.open += 1,
        }
    }
    p
}

/// Every repository the desktop's release tab lists, by account and name, with its release worked
/// out: the read model's release view ([`release::report`]), so the repositories without autopilot
/// that are read for the release view only ([`ReadModel::release_only`]) are listed too (#2282).
/// Planning-off repositories, those switched off in the settings or stored as off and those of
/// accounts that are not connected are left out. Releases that hold no issue yet come last, so an
/// empty card never stands before the ones with work.
///
/// [`ReadModel::release_only`]: crate::orchestration::read_model::ReadModel::release_only
fn repo_releases(sources: &Sources) -> Vec<RepoRelease> {
    let report = release::report(&sources.model, None);
    let mut repos: Vec<RepoRelease> = report
        .repos
        .iter()
        .filter(|entry| listed(sources, entry))
        .map(|entry| {
            // A repository read for the release view only brings its own issues; the board's take
            // theirs from the board.
            let issues = entry
                .issues
                .as_deref()
                .unwrap_or_else(|| sources.issues_of(&entry.account_id, &entry.full_name));
            let next = entry.release.releases.iter().find(|r| r.next);
            let mut items: Vec<ReleaseRow> = entry
                .release
                .items
                .iter()
                .map(|item| row(item, issues))
                .collect();
            items.sort_by_key(|r| (r.outside, r.state, r.number));
            let progress = progress(&items);
            let more = items.len().saturating_sub(ITEM_LIMIT);
            items.truncate(ITEM_LIMIT);
            RepoRelease {
                account: entry.account_id.clone(),
                repo: entry.full_name.clone(),
                title: next.map(|r| r.title.clone()),
                due: next.and_then(|r| r.due.clone()),
                progress,
                items,
                more,
            }
        })
        .collect();
    repos.sort_by(|a, b| {
        (a.items.is_empty(), &a.account, &a.repo).cmp(&(b.items.is_empty(), &b.account, &b.repo))
    });
    repos
}

/// Whether the phone lists `entry` of the release view: its account is connected and it is not
/// switched off. The stored state wins over the read model's, as on the desktop, so a repository
/// switched off a moment ago is gone at once; a repository without autopilot (`observed`) stays.
fn listed(sources: &Sources, entry: &release::RepoRelease) -> bool {
    let (account, repo) = (entry.account_id.as_str(), entry.full_name.as_str());
    if !sources.accounts.iter().any(|a| a == account) || sources.disabled(account, repo) {
        return false;
    }
    let state = sources
        .stored
        .get(account)
        .and_then(|states| states.get(repo))
        .copied()
        .unwrap_or(entry.state);
    state != RepoState::Off
}

/// The reply of `releases`.
#[must_use]
pub fn releases_view(sources: &Sources) -> ReleasesView {
    ReleasesView {
        orchestrator: sources.orchestrator,
        classifier: sources.model.polled_at.is_some() || !sources.model.repos.is_empty(),
        repos: if sources.orchestrator {
            repo_releases(sources)
        } else {
            Vec::new()
        },
    }
}

/// The version of what `releases` shows, for `sync`: a fingerprint of the whole reply, which
/// holds no time, so it changes exactly when the phone would show something else.
#[must_use]
pub fn releases_version(sources: &Sources) -> String {
    super::list_version(&serde_json::json!(releases_view(sources)))
}

/// `overview`: the desktop's overview page in short.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OverviewView {
    pub orchestrator: bool,
    /// The dispatcher answered.
    pub dispatcher: bool,
    /// The computer's state in one sentence; `None` until the window published its status page.
    pub desktop: Option<OverviewDesktop>,
    /// The workers running now, the longest running first ([`running_workers`]).
    pub workers: Vec<StatusWorker>,
    /// Every planning repository's current release, in short.
    pub releases: Vec<ReleaseShort>,
    /// Finished issues of the current releases, the highest number first (at most
    /// [`DONE_LIMIT`]).
    pub done: Vec<DoneIssue>,
}

/// The status page's sentence in the phone's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OverviewDesktop {
    pub summary: SummaryKind,
    /// How many parts need the person.
    pub count: usize,
    pub text: String,
}

/// One release's progress for the overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseShort {
    pub account: String,
    pub repo: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub progress: Progress,
}

/// A finished issue of a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoneIssue {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    /// `merged` or `closed`.
    pub state: RowState,
}

/// The reply of `overview` at `now` (unix seconds) in `lang`.
#[must_use]
pub fn overview_view(
    desktop: Option<&DesktopStatus>,
    sources: &Sources,
    lang: Option<&str>,
    now: i64,
) -> OverviewView {
    let repos = if sources.orchestrator {
        repo_releases(sources)
    } else {
        Vec::new()
    };
    let mut done: Vec<DoneIssue> = repos
        .iter()
        .flat_map(|r| {
            r.items
                .iter()
                .filter(|i| !i.outside && i.state.finished())
                .map(|i| DoneIssue {
                    account: r.account.clone(),
                    repo: r.repo.clone(),
                    number: i.number,
                    title: i.title.clone(),
                    state: i.state,
                })
        })
        .collect();
    done.sort_by(|a, b| {
        b.number
            .cmp(&a.number)
            .then_with(|| (&a.account, &a.repo).cmp(&(&b.account, &b.repo)))
    });
    done.truncate(DONE_LIMIT);
    OverviewView {
        orchestrator: sources.orchestrator,
        dispatcher: sources.workers.is_some(),
        desktop: desktop.map(|d| {
            let page = d.localized(lang);
            OverviewDesktop {
                summary: page.summary,
                count: page.count,
                text: page.text,
            }
        }),
        workers: running_workers(sources, now),
        releases: repos
            .into_iter()
            .map(|r| ReleaseShort {
                account: r.account,
                repo: r.repo,
                title: r.title,
                progress: r.progress,
            })
            .collect(),
        done,
    }
}

/// The version of what `overview` shows, for `sync`: the status page's and the releases'
/// fingerprints together, so a change of either reads the overview again.
#[must_use]
pub fn overview_version(desktop: Option<&DesktopStatus>, sources: &Sources) -> String {
    super::list_version(&serde_json::json!([
        status_version(desktop, sources),
        releases_version(sources)
    ]))
}

#[cfg(test)]
mod tests;
