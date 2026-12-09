//! The classifier's read model (spec 3, 6): per repository its state and per open issue the
//! computed readiness, dependencies, score and lease holder. Built from the last poll and
//! served over the local socket; observed repositories are included (read only).

use super::config::{Config, RepoState, ScoreWeights};
use super::dep_graph::{self, Edges, Node};
use super::dependencies::{self, Key, Resolution};
use super::release::{self, ReleaseModel};
use super::trust::{self, Actor, Permission, Subject, TrustRules};
use super::{Lease, catalog, parse_audit};
use crate::forge::maintenance::Milestone;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{Comment, IssueKind, Repo};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Readiness {
    Ready,
    Blocked,
    NeedsClarification,
    /// An untrusted author's issue waits for an approval question (spec 5.3).
    NeedsApproval,
    NeedsHuman,
    InProgress,
    InReview,
    Stalled,
    /// `extern`: never dispatched. (`prd` was one until #1816.)
    Held,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseHolder {
    pub worker: String,
    pub host: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    /// The lease still holds its issue at the poll ([`Lease::holds`]): not expired and the issue
    /// still in progress or in review. `false` for a lease left behind (expired, or the issue was
    /// flagged or sent back), which is not work in progress.
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub active: bool,
    /// The Gitoodo machine that wrote the lease (`Lease::origin`); `None` for older leases.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub origin: Option<String>,
    /// The lease was taken on this machine by this machine's dispatcher (its lease file or the
    /// origin says so), set by the classifier after the poll ([`super::orphans::mark_ours`]).
    /// Such a lease is work only while that dispatcher runs the worker; otherwise the issue is
    /// orphaned (#337).
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub ours: bool,
    /// The lease's id (`Lease::id`): a dispatcher that took over a worker from its local lease
    /// alone reports the run done with it. Empty from older classifiers.
    #[serde(
        default,
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub id: String,
}

impl LeaseHolder {
    /// The holder of `lease` at the poll at `now`; `ours` is set later.
    fn of(lease: Lease, canonical: &BTreeSet<String>, now: OffsetDateTime) -> Self {
        Self {
            active: lease.holds(canonical, now),
            id: lease.id,
            worker: lease.worker,
            host: lease.host,
            expires_at: lease.expires_at,
            origin: lease.origin,
            ours: false,
        }
    }
}

/// The open pull request that closes an issue (`Closes #n`), for the board row (#583).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedPull {
    pub number: u64,
    /// `html_url` exactly as the forge returned it.
    pub html_url: String,
    /// The dispatcher enabled auto-merge at the forge: the forge merges by itself, a hold or
    /// veto no longer stops it. Filled from the dispatcher's file when the model is served.
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub auto_merge: bool,
    /// Why the dispatcher's merge waits right now (review slot, update turn, checks, ...). Filled
    /// from the dispatcher's wait file when the model is served
    /// ([`super::dispatch::pr_queue::FILE_NAME`]).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub wait: Option<super::dispatch::pr_queue::PrWait>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueModel {
    pub number: u64,
    pub title: String,
    pub html_url: String,
    /// Actual label names as on the forge.
    pub labels: Vec<String>,
    pub readiness: Readiness,
    /// Referenced issues as `owner/repo#n`.
    pub dependencies: Vec<String>,
    /// The issue depends on itself (spec 5.5); its readiness is `needs-clarification`.
    pub cycle: bool,
    /// Open parts of this split issue that wait for it themselves (#2109): its wait for them is
    /// Gitoodo's own edge and does not count ([`dep_graph::settle_parts`]), so it may start. The
    /// writer hands them to the claims ([`super::Writer::note_focus`]).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub cycle_parts: Vec<u64>,
    pub score: i64,
    /// Title of the milestone the issue belongs to, when it has one (#569).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub milestone: Option<String>,
    /// The manual boost label (`score.boost_label`) is on the issue (#352).
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub boosted: bool,
    /// Why the intake decided as it did (who wrote the issue, whether it is complete), so the
    /// app can show it (spec 5.3, 5.4). `None` while nothing special applies.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub reason: Option<super::intake::Reason>,
    /// The login of the author while the issue waits for an approval because of them
    /// ([`super::intake::Reason::UntrustedAuthor`]), so the app can name who wrote it (#1677).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub author: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub lease: Option<LeaseHolder>,
    /// Set while no reachable host satisfies the issue's `os:`/`host:` labels (#565). Filled
    /// from the dispatcher's wait file when the model is served, not by the classifier poll.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub host_wait: Option<crate::host_wait::HostWait>,
    /// Set while the issue's worker waits for the test desktop (#986): in its line or until the
    /// person at it pauses. Filled from the worker's wait file when the model is served.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub desktop_wait: Option<crate::desktop_wait::DesktopWait>,
    /// Set while the ready issue waits for a running branch that changes the same files (#1576),
    /// for the queue row's hover text. Filled from the overlap wait file when the model is
    /// served.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub overlap_wait: Option<super::dispatch::overlap::Wait>,
    /// Set while the ready issue is held because its worker waits for a busy shared resource
    /// (`gitoodo worker needs --resource`, or the person's answer to wait): the board shows it
    /// waiting until then, not ready. Filled from the dispatcher's hold file when the model is
    /// served.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub resource_wait: Option<crate::resource_wait::ResourceWait>,
    /// Why the autopilot gave up on a `stalled` issue, when the dispatcher recorded it. Filled
    /// from the dispatcher's stall file when the model is served, only while the issue is stalled.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub stall: Option<crate::stall::Stall>,
    /// The resolver's attempt on a `stalled` issue while it is queued or runs
    /// (`docs/orchestrator/resolver.md`). Filled from the dispatcher's resolver file when the model is
    /// served, only while the issue is stalled.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub resolver: Option<crate::resolver::ResolverView>,
    /// A `stalled` issue that moves again by itself ([`crate::resolver::Stuck::Nobody`]): a
    /// working copy another run held, or the resolver's outcome being applied. Nobody's to look
    /// at; the app counts it nowhere (#1493).
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub passing: bool,
    /// What the resolver did when it got the issue moving (#1493), while the issue is open and
    /// not stuck. Filled from the dispatcher's resolver file when the model is served.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub resolved_by: Option<crate::resolver::ResolverDone>,
    /// The issue's place in triage's line (0 = next) while it waits for its assessment
    /// (`docs/orchestrator/triage.md`). Filled from the triage file when the model is served.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub triage_waiting: Option<u32>,
    /// The machine the issue's run was moved to for its desktop tests, while that run lasts
    /// (`desktop_move`). Filled from the dispatcher's note when the model is served.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub desktop_moved: Option<String>,
    /// The emergency brake ended a process of this run (#2997): a finished note on the card,
    /// without a question. Filled from the watchdog's record when the model is served.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub emergency_stop: Option<crate::emergency_stop::EmergencyStop>,
    /// The open pull request of an issue in review (#583); `None` when there is none or the
    /// forge did not list it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub pull: Option<LinkedPull>,
    /// The classifier decision that made the issue ready (#749): set by the classifier while
    /// the issue stays ready, so the dispatcher links its run to that decision and times the
    /// queue wait.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub ready: Option<ReadyDecision>,
    /// Why the issue is in the next release (spec 10); `None` when it is not, so the board offers
    /// "Ins nächste Release" or "Aus Release entfernen".
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub release: Option<release::Reason>,
    /// The issue belongs to the next release ([`release::first_in_queue`]: the release scope,
    /// the next release milestone and their dependencies), so the queue takes it before every
    /// issue outside it, whatever their scores (release management rule 12).
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub next_release: bool,
    /// The version of the release the issue is in (rule 6, "release on the issue"): its open
    /// release milestone, else the next release's when the issue is in its scope. `None` outside
    /// every release and while the next release has no version yet (then [`Self::release`] says
    /// it is in the next one). Only with release planning on.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub release_title: Option<String>,
    /// When the issue was opened, so the release plan can show its age (#1439). `None` from
    /// older services.
    #[serde(
        default,
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub created_at: Option<OffsetDateTime>,
    /// The repository's release focus leaves the issue out (#1442): the autopilot starts no new
    /// worker on it, triage and the resolver still look at it. `false` while no focus limits
    /// the repository.
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub outside_focus: bool,
}

impl IssueModel {
    /// The issue is in the queue's first group ([`goes_first`]).
    #[must_use]
    pub const fn goes_first(&self) -> bool {
        goes_first(self.next_release, self.boosted)
    }

    /// The autopilot may start a new worker on the issue: it is ready and inside the
    /// repository's release focus (#1442).
    #[must_use]
    pub fn startable(&self) -> bool {
        self.readiness == Readiness::Ready && !self.outside_focus
    }
}

/// The queue's first group: issues of the next release (release management rule 12) and issues
/// a person moved to the front by hand (the boost). Inside each group the score decides.
#[must_use]
pub const fn goes_first(next_release: bool, boosted: bool) -> bool {
    next_release || boosted
}

/// When and under which correlation ID the classifier found an issue ready (#749).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadyDecision {
    /// `cid` of the `classifier.ready` log line.
    pub cid: String,
    /// Unix milliseconds of the decision.
    pub since_ms: i64,
}

/// Carries the ready decisions of `previous` over to the issues of `next` that are still ready
/// and makes a new one (`new_cid`, `now_ms`) for each issue that just became ready. Returns the
/// new decisions with the issue key and the readiness the issue had before (`None` when it was
/// not in the previous model).
/// Why an issue counts as ready, for the `classifier.ready` log line: it carries the ready label
/// (set by hand, by the intake or after an approval), or a trusted author wrote a complete
/// description and the label is not set yet (spec 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadyVia {
    Label,
    TrustedAuthor,
}

impl ReadyVia {
    /// From the intake reason of a ready issue: without a reason it is ready by its description.
    #[must_use]
    pub const fn of(reason: Option<super::intake::Reason>) -> Self {
        if reason.is_none() {
            Self::TrustedAuthor
        } else {
            Self::Label
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Label => "label",
            Self::TrustedAuthor => "trusted_author",
        }
    }
}

pub fn track_ready(
    previous: &[RepoModel],
    next: &mut [RepoModel],
    now_ms: i64,
    mut new_cid: impl FnMut() -> String,
) -> Vec<(String, ReadyDecision, Option<Readiness>, ReadyVia)> {
    let mut before: BTreeMap<(String, String, u64), (Readiness, Option<ReadyDecision>)> =
        BTreeMap::new();
    for repo in previous {
        for issue in &repo.issues {
            before.insert(
                (
                    repo.account_id.clone(),
                    repo.full_name.clone(),
                    issue.number,
                ),
                (issue.readiness, issue.ready.clone()),
            );
        }
    }
    let mut made = Vec::new();
    for repo in next {
        for issue in &mut repo.issues {
            if issue.readiness != Readiness::Ready {
                issue.ready = None;
                continue;
            }
            let key = (
                repo.account_id.clone(),
                repo.full_name.clone(),
                issue.number,
            );
            match before.get(&key) {
                Some((Readiness::Ready, Some(kept))) => issue.ready = Some(kept.clone()),
                other => {
                    let decision = ReadyDecision {
                        cid: new_cid(),
                        since_ms: now_ms,
                    };
                    made.push((
                        format!("{}/{}#{}", key.0, key.1, key.2),
                        decision.clone(),
                        other.map(|(readiness, _)| *readiness),
                        ReadyVia::of(issue.reason),
                    ));
                    issue.ready = Some(decision);
                }
            }
        }
    }
    made
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoModel {
    pub account_id: String,
    pub full_name: String,
    pub state: RepoState,
    /// Open issues, next release first, then highest score first.
    pub issues: Vec<IssueModel>,
    /// Release view (spec 10): open and finished items of the next release.
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub release: ReleaseModel,
    /// States that break Gitoodo's assumptions, with repair options (#477).
    #[serde(default, deserialize_with = "crate::lenient::or_default")]
    pub findings: Vec<super::findings::Finding>,
    /// Why the last poll of this repo failed (no secrets); `None` after a clean poll. One
    /// failing repo never stops the other repos of its account.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub poll_error: Option<String>,
    /// What the failed poll means for the user, so the app names the cause and the way out
    /// instead of the forge's raw reason; `None` after a clean poll.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub poll_problem: Option<PollProblem>,
    /// When this repo was last read in the classifier's current run (#1422), as of the start of
    /// that read (#1493: a label set while it ran may be missing from it); set as soon as its
    /// part of a poll is done, also in the middle of a poll, so the dispatcher can act on a
    /// fresh repo before the whole poll ends. `None` in the model kept from an earlier run.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "time::serde::rfc3339::option"
    )]
    pub polled_at: Option<OffsetDateTime>,
}

impl RepoModel {
    /// `account/owner/name`.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}/{}", self.account_id, self.full_name)
    }

    /// The `ready` issues the release focus holds back, with the release it holds them for (its
    /// version, or `next` for a release without one); `None` when none waits.
    #[must_use]
    pub fn focus_held(&self) -> Option<(&str, Vec<u64>)> {
        let held: Vec<u64> = self
            .issues
            .iter()
            .filter(|i| i.readiness == Readiness::Ready && i.outside_focus)
            .map(|i| i.number)
            .collect();
        let release = self.release.focus.title.as_deref().unwrap_or("next");
        (!held.is_empty()).then_some((release, held))
    }
}

impl ReadModel {
    /// When the repo `full_name` of `account_id` was last read in the classifier's current run:
    /// its own read, else the end of the last whole poll.
    #[must_use]
    pub fn polled_at_of(&self, account_id: &str, full_name: &str) -> Option<OffsetDateTime> {
        self.repos
            .iter()
            .find(|r| r.account_id == account_id && r.full_name == full_name)
            .and_then(|r| r.polled_at)
            .or(self.polled_at)
    }

    /// Whether any repo was read in the classifier's current run.
    #[must_use]
    pub fn any_fresh(&self) -> bool {
        self.polled_at.is_some() || self.repos.iter().any(|r| r.polled_at.is_some())
    }

    /// Puts `fresh` in place of the repos with the same key (or after the others when new),
    /// leaving every other repo as it is: a poll publishes repo by repo, so no repo vanishes or
    /// shows empty in the middle of a poll (#1422).
    pub fn replace_repos(&mut self, fresh: Vec<RepoModel>) {
        for repo in fresh {
            match self
                .repos
                .iter_mut()
                .find(|r| r.account_id == repo.account_id && r.full_name == repo.full_name)
            {
                Some(slot) => *slot = repo,
                None => self.repos.push(repo),
            }
        }
    }
}

/// The cause of a repo's failed poll as the app explains it. Only the repo is affected: the
/// other repos of the account go on, and the app shows it at the repo, never as a fault of the
/// whole classifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PollProblem {
    /// The separate worker account that writes for this repo (#764) cannot see it (404) or may
    /// not write to it (403), e.g. a repository created on the forge after the worker account
    /// was set up. Giving that account write access fixes it.
    WorkerAccess { account_id: String, login: String },
    /// The user's own account cannot find or read the repository: renamed, moved, deleted, or
    /// the access was taken away.
    RepoAccess,
    /// The forge answered with a server error; every poll tries again.
    ForgeServer,
    /// The forge did not answer; every poll tries again.
    Network,
    /// Anything else; `poll_error` holds the reason.
    Other,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadModel {
    /// End of the poll the model was built from; `None` before the first poll finished.
    #[serde(with = "time::serde::rfc3339::option")]
    pub polled_at: Option<OffsetDateTime>,
    pub repos: Vec<RepoModel>,
    /// Repositories read for the release view only: listed and switched on, but neither worked
    /// on (no autopilot, on or paused) nor covered by the agent dashboard view, so not in `repos`.
    /// The release tab lists every repository the sidebar does, also those without autopilot;
    /// they are read at a slower pace than `repos` (see `docs/orchestrator/release.md`, "Which
    /// repositories"). Nothing plans with them: the board, the dispatcher and the other services
    /// read `repos` alone.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::lenient::or_default"
    )]
    pub release_only: Vec<RepoModel>,
}

/// Whether the manual boost label is on the issue; compared by its actual name, ignoring case.
pub fn boosted(weights: &ScoreWeights, labels: &[String]) -> bool {
    labels
        .iter()
        .any(|l| l.eq_ignore_ascii_case(&weights.boost_label))
}

/// The score weight of priority `p` (`priority:p<p>`); beyond p3 counts as p3.
#[must_use]
pub const fn priority_weight(weights: &ScoreWeights, p: u32) -> i64 {
    match p {
        0 => weights.p0,
        1 => weights.p1,
        2 => weights.p2,
        _ => weights.p3,
    }
}

/// Dispatcher order (spec 7.1 item 4): priority weight (the best label wins; missing = p1 for a
/// bug, else p2, see [`catalog::issue_priority`]),
/// plus age in full hours, manual boost and release bonus. `labels` are canonical names except
/// for the boost label, which is compared by its actual name. `release`: `Some` when the issue
/// belongs to the next release ([`release::first_in_queue`]: `release:next`, the
/// next release milestone or a dependency of such) and release planning is on for the repo, with
/// the days until that release is due (`None` inside: no due date). The bonus grows as the due
/// date nears ([`ScoreWeights::release_bonus_at`], #1850). The queue orders those issues before
/// all others anyway (release management rule 12); the bonus still orders them against boosted
/// issues and lifts the repository's best score for the fair share between repositories.
/// `docs/orchestrator/queue-order.md` explains every term with worked examples.
pub fn score(
    weights: &ScoreWeights,
    labels: &[String],
    canonical: &BTreeSet<String>,
    age_hours: i64,
    release: Option<Option<i64>>,
) -> i64 {
    let priority = catalog::issue_priority(canonical.iter().map(String::as_str));
    let base = priority_weight(weights, priority);
    let boost = boosted(weights, labels);
    base + weights.age_per_hour * age_hours.max(0)
        + if boost { weights.boost } else { 0 }
        + release.map_or(0, |due| weights.release_bonus_at(due))
}

/// Computed readiness (spec 5.1 precedence: blocking wins). `may_be_ready` is the trust
/// decision (spec 5.3); a `ready` label already on the issue counts as approved.
pub fn readiness(
    canonical: &BTreeSet<String>,
    dependencies: Resolution,
    may_be_ready: bool,
) -> Readiness {
    let has = |l: &str| canonical.contains(l);
    if has(catalog::IN_PROGRESS) {
        Readiness::InProgress
    } else if has(catalog::NEEDS_HUMAN) {
        // An open question beats `in-review` and `stalled` (#1535, #2415): whoever asked
        // (a worker, the resolver, triage, or an approval/review gate on a waiting pull request),
        // the issue waits for an answer and is nobody's to solve, also while `in-review` stays
        // on the issue for an open PR or a label write that should have taken `stalled` off
        // failed or is not read yet.
        Readiness::NeedsHuman
    } else if has(catalog::IN_REVIEW) {
        Readiness::InReview
    } else if has(catalog::STALLED) {
        Readiness::Stalled
    } else if dependencies == Resolution::Cycle {
        // `needs-clarification` set by hand is not a stop: the worker clarifies first (spec 5.1,
        // #1511); a dependency cycle needs a person.
        Readiness::NeedsClarification
    } else if dependencies == Resolution::Blocked || has(catalog::BLOCKED) {
        Readiness::Blocked
    } else if has(catalog::EXTERN) {
        Readiness::Held
    } else if has(catalog::READY) || may_be_ready {
        Readiness::Ready
    } else {
        Readiness::NeedsApproval
    }
}

struct Item {
    repo: usize,
    issue: crate::model::Issue,
    created_at: OffsetDateTime,
    /// When a closed issue was closed (the release forecast's throughput, #2671).
    closed_at: Option<OffsetDateTime>,
    milestone: Option<String>,
    milestone_id: Option<u64>,
    /// Its dependencies with their origin ([`dep_graph`]).
    refs: Edges,
    lease: Option<Lease>,
}

/// Release scope of one repository: number -> why it is in and what still blocks it.
/// Per issue of the scope: why it is in, what still blocks it and, for a dependency, the member
/// it belongs to ([`release::pulled_by`]).
type Scope = BTreeMap<u64, (release::Reason, Vec<u64>, Option<u64>)>;

/// Per repository: the next release's scope, the issues the queue takes first, the open
/// dependencies of every issue (for the later releases' items) and all its dependencies in the
/// repository, open or closed (to list a release's items below the ones needing them, #1824).
type Scopes = Vec<(
    Scope,
    BTreeSet<u64>,
    BTreeMap<u64, Vec<u64>>,
    BTreeMap<u64, BTreeSet<u64>>,
)>;

/// Release scope per repository and the issues the queue takes first there
/// ([`release::first_in_queue`]); `next` is each repository's next release milestone. Also
/// records whether planning is on and the release focus (#1442) in `out`; with planning off both
/// are empty and the focus limits nothing.
fn scopes(
    repos: &[(Repo, RepoState)],
    (items, closed): (&[Item], &[Item]),
    account_id: &str,
    config: &Config,
    milestones: &MilestoneRead,
    out: &mut [RepoModel],
) -> Scopes {
    let next = &milestones.next;
    let mut scopes = Vec::new();
    for (index, (repo, _)) in repos.iter().enumerate() {
        let rule = config
            .repos
            .iter()
            .find(|c| c.account_id == account_id && c.full_name == repo.full_name);
        let enabled = rule.is_none_or(|c| c.releases);
        out[index].release.enabled = enabled;
        let choice = rule.map(|c| c.release_focus.clone()).unwrap_or_default();
        let inputs: Vec<release::Input> = items
            .iter()
            .map(|i| (i, true))
            .chain(closed.iter().map(|i| (i, false)))
            .filter(|(i, _)| i.repo == index)
            .map(|(i, open)| release::Input {
                number: i.issue.number,
                open,
                labels: config.profile.labels(&i.issue.labels),
                dependencies: i.refs.in_repo(&repo.full_name),
                milestone: i.milestone_id,
            })
            .collect();
        let first = if enabled {
            release::first_in_queue(&inputs, next[index])
        } else {
            BTreeSet::new()
        };
        out[index].release.focus = if enabled {
            let open: Vec<(u64, String)> = milestones.planned[index]
                .iter()
                .filter(|m| !milestones.published[index].contains(&m.id))
                .map(|m| (m.id, m.title.clone()))
                .collect();
            release::focus(
                &choice,
                &inputs,
                next[index],
                milestones.read[index].then_some(open.as_slice()),
            )
            .allowing_overflow(rule.is_some_and(|c| c.release_focus_overflow))
            .admitting(rule.map_or(&[][..], |c| &c.release_focus_admitted), &inputs)
        } else {
            release::Focus {
                choice,
                ..release::Focus::default()
            }
        };
        let scope = if enabled {
            let reasons = release::scope(&inputs, next[index]);
            let via = release::pulled_by(&inputs, &reasons);
            reasons
                .into_iter()
                .map(|(number, reason)| {
                    let blockers = inputs
                        .iter()
                        .find(|i| i.number == number)
                        .map(|i| release::blockers(i, &inputs))
                        .unwrap_or_default();
                    (number, (reason, blockers, via.get(&number).copied()))
                })
                .collect()
        } else {
            BTreeMap::new()
        };
        let blockers = if enabled {
            inputs
                .iter()
                .map(|i| (i.number, release::blockers(i, &inputs)))
                .collect()
        } else {
            BTreeMap::new()
        };
        let deps = if enabled {
            inputs
                .iter()
                .map(|i| (i.number, i.dependencies.clone()))
                .collect()
        } else {
            BTreeMap::new()
        };
        scopes.push((scope, first, blockers, deps));
    }
    scopes
}

/// A closed issue counts as merged when the bot's ledger holds a completed lease for it.
async fn completed_by_bot(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    issue: &crate::model::Issue,
    writers: &[String],
) -> Result<bool, ForgeError> {
    if issue.comments == 0 {
        return Ok(false);
    }
    let comments = crate::forge::comment_cache::comments_of(adapter, repo, issue).await?;
    Ok(comments
        .iter()
        .filter(|c| writers.iter().any(|w| w.eq_ignore_ascii_case(&c.author)))
        .filter_map(|c| parse_audit(&c.body))
        .any(|l| {
            l.completed
                && l.work.repo == repo.full_name
                && l.work.item == crate::work_key::WorkItem::new(issue.kind, issue.number)
        }))
}

/// The open pull request per issue number of `repo`, the lowest-numbered when several link the
/// same issue. A failed listing yields none: the row then simply shows no pull request.
pub fn linked_pulls(pulls: &[crate::model::PullStatus]) -> BTreeMap<u64, LinkedPull> {
    let mut out: BTreeMap<u64, LinkedPull> = BTreeMap::new();
    for pull in pulls {
        for issue in &pull.linked_issues {
            let keep = out.get(issue).is_some_and(|p| p.number < pull.number);
            if !keep {
                out.insert(
                    *issue,
                    LinkedPull {
                        number: pull.number,
                        html_url: pull.html_url.clone(),
                        auto_merge: false,
                        wait: None,
                    },
                );
            }
        }
    }
    out
}

/// Linked pull requests, listed only for repositories with an issue in review (one call each).
async fn review_pulls(
    adapter: &dyn ForgeAdapter,
    repos: &[(Repo, RepoState)],
    items: &[Item],
    config: &Config,
) -> BTreeMap<usize, BTreeMap<u64, LinkedPull>> {
    let mut pulls = BTreeMap::new();
    for item in items {
        if pulls.contains_key(&item.repo)
            || !config
                .profile
                .labels(&item.issue.labels)
                .contains(catalog::IN_REVIEW)
        {
            continue;
        }
        let listed = adapter
            .open_pulls(&repos[item.repo].0)
            .await
            .unwrap_or_default();
        pulls.insert(item.repo, linked_pulls(&listed));
    }
    pulls
}

/// Open issues with comments, refs and lease, plus closed issues (for the release view).
async fn gather(
    adapter: &dyn ForgeAdapter,
    writers: &[String],
    repos: &[(Repo, RepoState)],
) -> Result<(Vec<Item>, Vec<Item>), ForgeError> {
    let mut items = Vec::new();
    let mut closed = Vec::new();
    for (index, (repo, _)) in repos.iter().enumerate() {
        let managed = match adapter.managed_issues(repo).await {
            Ok(list) => list,
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Vec::new(),
            Err(err) => return Err(err),
        };
        // A split issue waits for its open parts (#1012), like for a dependency line.
        let ours = |login: &str| writers.iter().any(|w| w.eq_ignore_ascii_case(login));
        let parts = dep_graph::parts(managed.iter().map(|m| &m.issue), &ours);
        for item in managed
            .iter()
            .filter(|m| !m.issue.open && m.issue.kind == IssueKind::Issue)
        {
            closed.push(Item {
                repo: index,
                issue: item.issue.clone(),
                created_at: item.created_at,
                closed_at: item.closed_at,
                milestone: item.milestone_title.clone(),
                milestone_id: item.milestone,
                refs: dep_graph::body(&item.issue, repo),
                lease: None,
            });
        }
        for item in managed
            .into_iter()
            .filter(|m| m.issue.open && m.issue.kind == IssueKind::Issue)
        {
            let comments: Vec<Comment> = if item.issue.comments > 0 {
                crate::forge::comment_cache::comments_of(adapter, repo, &item.issue).await?
            } else {
                Vec::new()
            };
            let refs = dep_graph::read(adapter, repo, &item.issue, &comments, &parts).await?;
            let audits: Vec<Lease> = comments
                .iter()
                .filter(|c| writers.iter().any(|w| w.eq_ignore_ascii_case(&c.author)))
                .filter_map(|c| parse_audit(&c.body))
                .filter(|l| {
                    l.work.repo == repo.full_name
                        && l.work.item
                            == crate::work_key::WorkItem::new(item.issue.kind, item.issue.number)
                })
                .collect();
            let lease = super::current_lease(audits.iter())
                .filter(|l| !l.completed)
                .cloned();
            items.push(Item {
                repo: index,
                issue: item.issue,
                created_at: item.created_at,
                closed_at: None,
                milestone: item.milestone_title,
                milestone_id: item.milestone,
                refs,
                lease,
            });
        }
    }
    Ok((items, closed))
}

/// The edges of every issue [`gather`] reads, per repository: what the tests compare with the
/// release pull (#2108).
#[cfg(test)]
pub(super) async fn edges(
    adapter: &dyn ForgeAdapter,
    writers: &[String],
    repos: &[Repo],
) -> Result<Vec<BTreeMap<u64, Edges>>, ForgeError> {
    let repos: Vec<(Repo, RepoState)> = repos
        .iter()
        .map(|r| (r.clone(), RepoState::Active))
        .collect();
    let (items, closed) = gather(adapter, writers, &repos).await?;
    let mut out = vec![BTreeMap::new(); repos.len()];
    for item in items.into_iter().chain(closed) {
        out[item.repo].insert(item.issue.number, item.refs);
    }
    Ok(out)
}

async fn cached_permission(
    adapter: &dyn ForgeAdapter,
    cache: &mut std::collections::BTreeMap<(usize, String), Permission>,
    index: usize,
    repo: &Repo,
    login: &str,
) -> Permission {
    let key = (index, login.to_ascii_lowercase());
    if let Some(known) = cache.get(&key) {
        return *known;
    }
    let found = super::intake::permission_of(adapter, repo, login).await;
    cache.insert(key, found);
    found
}

async fn author_decision(
    adapter: &dyn ForgeAdapter,
    cache: &mut std::collections::BTreeMap<(usize, String), Permission>,
    (index, repo): (usize, &Repo),
    (author, open): (&str, bool),
    rules: TrustRules<'_>,
) -> trust::Decision {
    let decide_with = |permission| {
        trust::decide(
            Subject::Issue,
            Actor {
                login: author,
                permission,
            },
            None,
            rules,
        )
    };
    let decision = decide_with(Permission::Unknown);
    if decision.may_be_ready || !open {
        return decision;
    }
    decide_with(cached_permission(adapter, cache, index, repo, author).await)
}

/// The open issues of `items` with their dependencies, plus the state of each dependency outside
/// them: a `closed` issue of the listing frees without a request of its own (#1456), any other is
/// looked up; a dependency that cannot be read stays out (the issue stays blocked).
async fn dependency_graph(
    adapter: &dyn ForgeAdapter,
    (items, closed): (&[Item], &[Item]),
    repos: &[(Repo, RepoState)],
    all_repos: &[Repo],
) -> BTreeMap<Key, Node> {
    let mut graph: BTreeMap<Key, Node> = items
        .iter()
        .map(|i| {
            (
                (repos[i.repo].0.full_name.clone(), i.issue.number),
                Node {
                    open: true,
                    deps: i.refs.clone(),
                },
            )
        })
        .collect();
    let missing: BTreeSet<Key> = items
        .iter()
        .flat_map(|i| i.refs.keys())
        .filter(|k| !graph.contains_key(*k))
        .cloned()
        .collect();
    let listed_closed: BTreeSet<(&str, u64)> = closed
        .iter()
        .map(|i| (repos[i.repo].0.full_name.as_str(), i.issue.number))
        .collect();
    for key in missing {
        if listed_closed.contains(&(key.0.as_str(), key.1)) {
            graph.insert(
                key,
                Node {
                    open: false,
                    deps: Edges::default(),
                },
            );
            continue;
        }
        let target = repos
            .iter()
            .map(|(r, _)| r)
            .chain(all_repos)
            .find(|r| r.full_name == key.0);
        // The classifier's lookup (#962): an open issue or pull request blocks, a closed or
        // merged one frees, an unknown one stays out of the graph and blocks.
        if let Ok(Some(open)) = dependencies::state_of(adapter, target, key.1).await {
            graph.insert(
                key,
                Node {
                    open,
                    deps: Edges::default(),
                },
            );
        }
    }
    graph
}

/// Each repository's next release milestone and its open releases in planning order (next
/// first); also sets the milestone findings in `out`. A failed read shows no finding and no
/// release; it never blocks the model, but a release focus then starts nothing (`read`). A
/// release published already ([`super::published`], #2990) is neither next nor a focus; the view
/// lists it after the others while its milestone is open.
async fn read_milestones(
    adapter: &dyn ForgeAdapter,
    account_id: &str,
    repos: &[(Repo, RepoState)],
    config: &Config,
    out: &mut [RepoModel],
) -> MilestoneRead {
    let mut read = MilestoneRead {
        next: vec![None; repos.len()],
        planned: vec![Vec::new(); repos.len()],
        published: vec![BTreeSet::new(); repos.len()],
        all: vec![Vec::new(); repos.len()],
        closed: vec![Vec::new(); repos.len()],
        read: vec![false; repos.len()],
    };
    for (index, (repo, _)) in repos.iter().enumerate() {
        if let Ok(milestones) = adapter.milestones(repo).await {
            out[index].findings = super::findings::detect(&milestones);
            let prefix = config
                .version_config(account_id, &repo.full_name)
                .tag_prefix;
            let published = super::published::published(adapter, repo, &prefix, &milestones).await;
            let upcoming = super::published::upcoming(&milestones, &published);
            read.next[index] = release::next_release(&upcoming);
            read.planned[index] = release::planning_order(&upcoming)
                .into_iter()
                .chain(release::open_releases(&milestones).filter(|m| published.contains(&m.id)))
                .cloned()
                .collect();
            read.published[index] = published;
            read.closed[index] = release::closed_releases(&milestones);
            read.all[index] = milestones;
            read.read[index] = true;
        }
    }
    read
}

/// The milestones of each repository as [`read_milestones`] found them.
struct MilestoneRead {
    /// The next release milestone.
    next: Vec<Option<u64>>,
    /// The open releases in planning order.
    planned: Vec<Vec<Milestone>>,
    /// The open releases that are published already.
    published: Vec<BTreeSet<u64>>,
    /// Every milestone as read, for the published releases' findings (#2994).
    all: Vec<Vec<Milestone>>,
    /// The closed releases, highest version first (#1419).
    closed: Vec<Vec<release::ClosedRelease>>,
    /// The milestones could be read.
    read: Vec<bool>,
}

/// The closed issues of the releases: members of the next release go into `out`, those of a
/// later release come back as (milestone id, item) per repository.
#[expect(
    clippy::too_many_arguments,
    reason = "a part of `collect` with its inputs"
)]
async fn closed_release_items(
    adapter: &dyn ForgeAdapter,
    repos: &[(Repo, RepoState)],
    closed: Vec<Item>,
    scopes: &Scopes,
    next: &[Option<u64>],
    planned: &[Vec<Milestone>],
    writers: &[String],
    out: &mut [RepoModel],
) -> Result<Vec<Vec<(u64, release::Item)>>, ForgeError> {
    let mut later: Vec<Vec<(u64, release::Item)>> = vec![Vec::new(); repos.len()];
    for item in closed {
        let member = scopes[item.repo].0.get(&item.issue.number).cloned();
        let later_id = later_release(next[item.repo], &planned[item.repo], item.milestone_id);
        if member.is_none() && later_id.is_none() {
            continue;
        }
        let repo = &repos[item.repo].0;
        let merged = completed_by_bot(adapter, repo, &item.issue, writers).await?;
        let entry = release::Item {
            number: item.issue.number,
            title: item.issue.title,
            html_url: item.issue.html_url,
            state: release::state(false, false, merged),
            reason: member
                .as_ref()
                .map_or(release::Reason::Milestone, |(reason, ..)| *reason),
            blockers: Vec::new(),
            late_blockers: Default::default(),
            via: member.as_ref().and_then(|(.., via)| *via),
            repo: None,
            labels: item.issue.labels,
            queue: None,
        };
        match (member, later_id) {
            (None, Some(id)) => later[item.repo].push((id, entry)),
            _ => out[item.repo].release.items.push(entry),
        }
    }
    Ok(later)
}

/// The open dependencies in another watched repository of every open release member (#1824):
/// per repository `(later release id or None for the next, item)`, listed under the member
/// (`via`) and never a member themselves; the release waits for them while they are open.
fn foreign_dependencies(
    repos: &[(Repo, RepoState)],
    items: &[Item],
    scopes: &Scopes,
    (next, planned): (&[Option<u64>], &[Vec<Milestone>]),
    config: &Config,
) -> Vec<Vec<(Option<u64>, release::Item)>> {
    let mut out: Vec<Vec<(Option<u64>, release::Item)>> = vec![Vec::new(); repos.len()];
    let mut seen: BTreeSet<(usize, Option<u64>, String, u64)> = BTreeSet::new();
    for item in items {
        let own = &repos[item.repo].0.full_name;
        let member = scopes[item.repo]
            .0
            .get(&item.issue.number)
            .is_some_and(|(reason, ..)| *reason != release::Reason::Dependency);
        let release = if member {
            None
        } else if let Some(id) =
            later_release(next[item.repo], &planned[item.repo], item.milestone_id)
        {
            Some(id)
        } else {
            continue;
        };
        for (name, number) in item.refs.keys().filter(|(name, _)| name != own) {
            let Some(dep) = items
                .iter()
                .find(|d| d.issue.number == *number && repos[d.repo].0.full_name == *name)
            else {
                continue;
            };
            if !seen.insert((item.repo, release, name.clone(), *number)) {
                continue;
            }
            let canonical = config.profile.labels(&dep.issue.labels);
            let working =
                canonical.contains(catalog::IN_PROGRESS) || canonical.contains(catalog::IN_REVIEW);
            out[item.repo].push((
                release,
                release::Item {
                    number: *number,
                    title: dep.issue.title.clone(),
                    html_url: dep.issue.html_url.clone(),
                    state: release::state(true, working, false),
                    reason: release::Reason::Dependency,
                    blockers: Vec::new(),
                    late_blockers: Default::default(),
                    via: Some(item.issue.number),
                    repo: Some(name.clone()),
                    labels: dep.issue.labels.clone(),
                    queue: None,
                },
            ));
        }
    }
    out
}

/// The later release (an open release milestone that is not the next) an issue's milestone is.
fn later_release(next: Option<u64>, planned: &[Milestone], milestone: Option<u64>) -> Option<u64> {
    let id = milestone?;
    (next != Some(id) && planned.iter().any(|m| m.id == id)).then_some(id)
}

/// The version of an issue's release: its open release milestone, else the next release's when
/// the issue is in its scope.
fn release_title(
    planned: &[Milestone],
    next: Option<u64>,
    milestone: Option<u64>,
    in_scope: bool,
) -> Option<String> {
    let find = |id: u64| planned.iter().find(|m| m.id == id);
    milestone
        .and_then(find)
        .or_else(|| next.filter(|_| in_scope).and_then(find))
        .map(|m| m.title.clone())
}

/// "Only handle new issues" (#598): the backlog opened before the repo was switched on stays
/// alone, so only an explicit `ready` label makes such an issue ready (`state` drops to
/// `NeedsApproval`). Returns the intake's reason for the issue.
fn backlog_rule(
    repo: Option<&super::config::RepoConfig>,
    item: &Item,
    canonical: &BTreeSet<String>,
    may_be_ready: bool,
    state: &mut Readiness,
) -> Option<super::intake::Reason> {
    let left_alone = repo.and_then(|c| c.backlog_for(item.created_at))
        == Some(super::config::Backlog::New)
        && !canonical.contains(catalog::READY);
    if left_alone {
        if *state == Readiness::Ready {
            *state = Readiness::NeedsApproval;
        }
        return Some(super::intake::Reason::Backlog);
    }
    super::intake::reason(canonical, may_be_ready, &item.issue.body)
}

/// The intake reason the app shows (#1677): an approval only while the issue waits for one.
/// The intake asks only about an issue on its way into the queue, so a held (`extern`),
/// blocked or otherwise sorted issue of an untrusted author shows its own state, not an approval
/// nobody asks for; it is asked once the issue is due. A worker's follow-up waiting for approval
/// reads as such (`follow_up`), not as a stranger's contribution.
fn shown_reason(
    reason: Option<super::intake::Reason>,
    follow_up: bool,
    state: Readiness,
) -> Option<super::intake::Reason> {
    use super::intake::Reason;
    match reason {
        Some(Reason::UntrustedAuthor)
            if !matches!(state, Readiness::NeedsApproval | Readiness::NeedsHuman) =>
        {
            None
        }
        Some(Reason::UntrustedAuthor) if follow_up => Some(Reason::FollowUp),
        other => other,
    }
}

/// Reads all open issues of `repos` (state per repo) and builds their models. `all_repos` are
/// the account's repositories, used to look up cross-repository dependencies. Forge errors on a
/// single dependency lookup fail closed (the issue stays blocked); listing errors propagate.
/// `me` is the login the orchestrator writes with; lease comments by `me` or by one of the
/// earlier `writers` count (#764, [`super::acting::known_writers`]).
///
/// # Errors
/// The first [`ForgeError`] while listing issues or comments.
#[expect(
    clippy::too_many_arguments,
    reason = "one read of the whole model; the inputs are independent"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one literal of every issue field, most of them overlays filled when served"
)]
pub async fn collect(
    adapter: &dyn ForgeAdapter,
    account_id: &str,
    me: &str,
    writers: &[String],
    repos: &[(Repo, RepoState)],
    all_repos: &[Repo],
    config: &Config,
    now: OffsetDateTime,
) -> Result<Vec<RepoModel>, ForgeError> {
    let writers: Vec<String> = std::iter::once(me.to_owned())
        .chain(writers.iter().cloned())
        .collect();
    let (items, closed) = gather(adapter, &writers, repos).await?;
    let mut graph = dependency_graph(adapter, (&items, &closed), repos, all_repos).await;
    // A split's own edge in a cycle does not count (#2109): the parent may start.
    let mut cycle_parts: BTreeMap<Key, Vec<u64>> = BTreeMap::new();
    for (parent, part) in dep_graph::settle_parts(&mut graph) {
        cycle_parts.entry(parent).or_default().push(part.1);
    }
    // Trusted automatically like in the intake (`acting::auto_trusted`, #337, #916): the account
    // writing now (`me`, the worker account), the repo's own account (the token owner, the first
    // of the given `writers`) and the earlier write logins of the forge host.
    let trusted: Vec<String> = config
        .trusted_authors
        .iter()
        .chain(writers.iter())
        .cloned()
        .collect();
    let rules = TrustRules {
        own_bot: me,
        trusted_authors: &trusted,
    };
    let mut out = empty_models(account_id, repos);
    let milestones = read_milestones(adapter, account_id, repos, config, &mut out).await;
    let scopes = scopes(
        repos,
        (&items, &closed),
        account_id,
        config,
        &milestones,
        &mut out,
    );
    // A published release that still holds open issues (#2994): one card to move them on.
    for (index, repo) in out.iter_mut().enumerate() {
        if !repo.release.enabled {
            continue;
        }
        let open: Vec<(u64, u64)> = items
            .iter()
            .filter(|i| i.repo == index)
            .filter_map(|i| Some((i.milestone_id?, i.issue.number)))
            .collect();
        repo.findings.extend(super::findings::published_releases(
            &milestones.all[index],
            &milestones.published[index],
            &open,
        ));
    }
    let (next, mut planned) = (milestones.next, milestones.planned);
    for (index, list) in planned.iter_mut().enumerate() {
        if !out[index].release.enabled {
            list.clear();
        }
    }
    for (repo, closed) in out.iter_mut().zip(milestones.closed) {
        if repo.release.enabled {
            repo.release.closed = closed;
        }
    }
    // Days until each repository's next release is due (#1850); `None` without a due date.
    let today = release::local_today(now);
    let due_in: Vec<Option<i64>> = (0..repos.len())
        .map(|index| {
            release::next_due(&planned[index], next[index])
                .and_then(|due| release::due_in_days(&due, today))
        })
        .collect();
    // When each issue was opened and closed, for the release forecast (#2671).
    let items_times: Vec<(usize, u64, OffsetDateTime, Option<OffsetDateTime>)> = items
        .iter()
        .chain(&closed)
        .map(|i| (i.repo, i.issue.number, i.created_at, i.closed_at))
        .collect();
    let mut later = closed_release_items(
        adapter, repos, closed, &scopes, &next, &planned, &writers, &mut out,
    )
    .await?;
    // The author's real permission, once per repository and login; a failed lookup is Unknown
    // and therefore untrusted (spec 5.3). Rule-trusted authors need no lookup.
    let mut permissions: BTreeMap<(usize, String), Permission> = BTreeMap::new();
    let pulls = review_pulls(adapter, repos, &items, config).await;
    let created: Created = items
        .iter()
        .map(|i| ((i.repo, i.issue.number), i.created_at))
        .collect();
    for (index, foreign) in foreign_dependencies(repos, &items, &scopes, (&next, &planned), config)
        .into_iter()
        .enumerate()
    {
        for (release, entry) in foreign {
            match release {
                Some(id) => later[index].push((id, entry)),
                None => out[index].release.items.push(entry),
            }
        }
    }
    for mut item in items {
        let key = (repos[item.repo].0.full_name.clone(), item.issue.number);
        let resolution = dep_graph::resolve(&graph, &key).resolution();
        let cycle_parts = cycle_parts.remove(&key).unwrap_or_default();
        for part in &cycle_parts {
            item.refs.remove(&(key.0.clone(), *part));
        }
        let canonical = config.profile.labels(&item.issue.labels);
        let weights = config.score_for(account_id, &repos[item.repo].0.full_name);
        let decision = author_decision(
            adapter,
            &mut permissions,
            (item.repo, &repos[item.repo].0),
            (&item.issue.author, item.issue.open),
            rules,
        )
        .await;
        // A worker's follow-up (spec 8.3) or part (#1012) is ready only once the intake set
        // `ready` (at once, or after a trusted person's approval where the repo asks for one),
        // although Gitoodo's account wrote it.
        let worker_written = super::follow_up::is_worker_written(&item.issue.body);
        let may_be_ready = decision.may_be_ready && !worker_written;
        let mut state = readiness(&canonical, resolution, may_be_ready);
        // A complete-enough description is the only way to `ready` without a label (spec 5.4).
        if state == Readiness::Ready
            && !canonical.contains(catalog::READY)
            && !super::intake::body_is_complete(&item.issue.body)
        {
            state = Readiness::NeedsClarification;
        }
        let repo_config = config.repo(account_id, &repos[item.repo].0.full_name);
        // Its author is still the own account: only a repo that asks about follow-ups (#950)
        // has it wait for an approval.
        let follow_up_waits = decision.may_be_ready
            && worker_written
            && config.follow_up_approval(account_id, &repos[item.repo].0.full_name);
        let author_ok = decision.may_be_ready && !follow_up_waits;
        let intake_reason = backlog_rule(repo_config, &item, &canonical, author_ok, &mut state);
        let intake_reason = shown_reason(intake_reason, follow_up_waits, state);
        let age = (now - item.created_at).whole_hours();
        let member = scopes[item.repo].0.get(&item.issue.number).cloned();
        let next_release = scopes[item.repo].1.contains(&item.issue.number);
        let outside_focus = !out[item.repo].release.focus.admits(item.issue.number);
        let reason = member.as_ref().map(|(reason, ..)| *reason);
        let working = canonical.contains(catalog::IN_PROGRESS)
            || canonical.contains(catalog::IN_REVIEW)
            || item
                .lease
                .as_ref()
                .is_some_and(|l| l.holds(&canonical, now));
        // In the next release (`None`) or in a later one, with its blockers.
        let place = member
            .map(|(reason, blockers, via)| (None, reason, blockers, via))
            .or_else(|| {
                let id = later_release(next[item.repo], &planned[item.repo], item.milestone_id)?;
                let blockers = scopes[item.repo].2.get(&item.issue.number).cloned();
                Some((
                    Some(id),
                    release::Reason::Milestone,
                    blockers.unwrap_or_default(),
                    None,
                ))
            });
        if let Some((later_id, reason, blockers, via)) = place {
            let entry = release::Item {
                number: item.issue.number,
                title: item.issue.title.clone(),
                html_url: item.issue.html_url.clone(),
                state: release::state(true, working, false),
                reason,
                blockers,
                late_blockers: Default::default(),
                via,
                repo: None,
                labels: item.issue.labels.clone(),
                queue: None,
            };
            if reason == release::Reason::Dependency
                && let Some(id) =
                    later_release(next[item.repo], &planned[item.repo], item.milestone_id)
            {
                let mut own = entry.clone();
                own.reason = release::Reason::Milestone;
                own.via = None;
                later[item.repo].push((id, own));
            }
            match later_id {
                Some(id) => later[item.repo].push((id, entry)),
                None => out[item.repo].release.items.push(entry),
            }
        }
        let release_title = release_title(
            &planned[item.repo],
            next[item.repo],
            item.milestone_id,
            reason.is_some(),
        );
        out[item.repo].issues.push(IssueModel {
            number: item.issue.number,
            title: item.issue.title.clone(),
            html_url: item.issue.html_url.clone(),
            readiness: state,
            reason: intake_reason,
            author: (intake_reason == Some(super::intake::Reason::UntrustedAuthor))
                .then(|| item.issue.author.clone()),
            dependencies: item.refs.keys().map(|(r, n)| format!("{r}#{n}")).collect(),
            cycle: resolution == Resolution::Cycle,
            cycle_parts,
            score: score(
                weights,
                &item.issue.labels,
                &canonical,
                age,
                next_release.then_some(due_in[item.repo]),
            ),
            milestone: item.milestone.clone(),
            boosted: boosted(weights, &item.issue.labels),
            lease: item.lease.map(|l| LeaseHolder::of(l, &canonical, now)),
            pull: canonical
                .contains(catalog::IN_REVIEW)
                .then(|| pulls.get(&item.repo)?.get(&item.issue.number).cloned())
                .flatten(),
            labels: item.issue.labels,
            host_wait: None,
            desktop_wait: None,
            overlap_wait: None,
            resource_wait: None,
            stall: None,
            resolver: None,
            passing: false,
            resolved_by: None,
            triage_waiting: None,
            desktop_moved: None,
            emergency_stop: None,
            ready: None,
            release: reason,
            next_release,
            release_title,
            created_at: Some(item.created_at),
            outside_focus,
        });
    }
    for repo in &mut out {
        settle_focus(repo);
    }
    sort(&mut out, &created);
    let mut times: Vec<super::release_forecast::Times> = vec![BTreeMap::new(); out.len()];
    for (repo, number, opened, closed) in items_times {
        times[repo].insert(number, (opened, closed));
    }
    for (index, repo) in out.iter_mut().enumerate() {
        let deps = &scopes[index].3;
        release::link(&mut repo.release.items, deps);
        let items = &repo.release.items;
        repo.release.releases =
            planned_releases(&planned[index], next[index], items, &later[index], deps);
        super::release_forecast::set_forecasts(
            &mut repo.release.releases,
            &times[index],
            now,
            today,
        );
        release::mark_late_blockers(&mut repo.release);
        mark_queue(repo);
    }
    Ok(out)
}

/// Gives each release item of `repo` its place in the dispatcher's order (#1716): its index in
/// the repository's issues, which [`sort`] put in that order. Closed items have none.
fn mark_queue(repo: &mut RepoModel) {
    let place: BTreeMap<u64, u32> = repo
        .issues
        .iter()
        .enumerate()
        .map(|(i, issue)| (issue.number, u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    let release = &mut repo.release;
    let items = release
        .items
        .iter_mut()
        .chain(release.releases.iter_mut().flat_map(|r| r.items.iter_mut()));
    for item in items {
        item.queue = place.get(&item.number).copied();
    }
}

/// Settles the release focus of `repo` over its issues' readiness ([`release::Focus::settle`],
/// the user's rule, which replaced #1691's fallback): when nothing in focus is ready while ready
/// issues wait outside, the focus is held, and every issue outside it stays out: the autopilot
/// starts nothing new in the repository until the release has a ready issue. Only when the
/// person allowed it ([`release::Focus::overflow_allowed`]) do the issues in no release go
/// meanwhile ([`release::Focus::overflow`]).
pub fn settle_focus(repo: &mut RepoModel) {
    let focus = &mut repo.release.focus;
    focus.settle(
        repo.issues
            .iter()
            .map(|i| (i.number, i.readiness == Readiness::Ready)),
    );
    // A ready issue in no release while the person allows them makes the focus overflow, so
    // for ready issues this is `admits`; an issue in progress there counts as let in too, so
    // its worker may start again after its run ends (`Focus::admits_restart`).
    for issue in &mut repo.issues {
        issue.outside_focus = !focus.admits_restart(issue.number);
    }
}

/// One model per repository, without issues yet.
fn empty_models(account_id: &str, repos: &[(Repo, RepoState)]) -> Vec<RepoModel> {
    repos
        .iter()
        .map(|(repo, state)| RepoModel {
            account_id: account_id.to_owned(),
            full_name: repo.full_name.clone(),
            state: *state,
            issues: Vec::new(),
            release: ReleaseModel::default(),
            findings: Vec::new(),
            poll_error: None,
            poll_problem: None,
            polled_at: None,
        })
        .collect()
}

/// The open releases of one repository for the release view: `planned` in planning order, the
/// next one with the scope's `items`, the later ones with their milestone's issues.
fn planned_releases(
    planned: &[Milestone],
    next: Option<u64>,
    items: &[release::Item],
    later: &[(u64, release::Item)],
    deps: &BTreeMap<u64, BTreeSet<u64>>,
) -> Vec<release::PlannedRelease> {
    planned
        .iter()
        .map(|m| {
            let is_next = next == Some(m.id);
            let mut own: Vec<release::Item> = if is_next {
                items.to_vec()
            } else {
                later
                    .iter()
                    .filter(|(id, _)| *id == m.id)
                    .map(|(_, item)| item.clone())
                    .collect()
            };
            if !is_next {
                release::link(&mut own, deps);
            }
            release::sort(&mut own);
            release::PlannedRelease {
                id: m.id,
                title: m.title.clone(),
                due: m.due.clone(),
                next: is_next,
                items: own,
                forecast: None,
            }
        })
        .collect()
}

/// Creation time per (repository index, issue number).
type Created = BTreeMap<(usize, u64), OffsetDateTime>;

/// Release items in their order; issues of the queue's first group first ([`goes_first`]: the
/// next release and boosted issues), then highest score first, ties to the older issue, then the lower number, like the
/// dispatcher's pick (#962).
fn sort(out: &mut [RepoModel], created: &Created) {
    for (index, repo) in out.iter_mut().enumerate() {
        release::sort(&mut repo.release.items);
        let created = |n: u64| created.get(&(index, n)).copied();
        repo.issues.sort_by(|a, b| {
            b.goes_first()
                .cmp(&a.goes_first())
                .then(b.score.cmp(&a.score))
                .then(created(a.number).cmp(&created(b.number)))
                .then(a.number.cmp(&b.number))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_item(number: u64) -> release::Item {
        release::Item {
            number,
            title: "t".into(),
            html_url: String::new(),
            state: release::State::Open,
            reason: release::Reason::Milestone,
            blockers: Vec::new(),
            late_blockers: Default::default(),
            via: None,
            repo: None,
            labels: Vec::new(),
            queue: None,
        }
    }

    #[test]
    fn read_model_names_only_later_and_unplanned_blockers() {
        let mut repo = repo_with(&[]);
        repo.release.items = vec![release_item(3), release_item(9)];
        repo.release.releases = vec![release::PlannedRelease {
            id: 1,
            title: "v2.0.0".into(),
            due: None,
            next: false,
            items: vec![release_item(5)],
            forecast: None,
        }];
        repo.release.items[0].blockers = vec![5, 9, 22];
        release::mark_late_blockers(&mut repo.release);
        assert_eq!(
            repo.release.items[0].late_blockers,
            BTreeMap::from([(5, Some("v2.0.0".into())), (22, None)])
        );
    }

    /// The classifier's reply is an internally tagged enum; its number-keyed `late_blockers`
    /// must come back from the JSON line, or the app shows no release and no board at all.
    #[test]
    fn late_blockers_survive_the_classifiers_reply() {
        let mut repo = repo_with(&[]);
        let mut item = release_item(2210);
        item.blockers = vec![1899, 7];
        item.late_blockers = BTreeMap::from([(1899, Some("0.2.0".into())), (7, None)]);
        repo.release.items = vec![item];
        let model = ReadModel {
            polled_at: None,
            repos: vec![repo],
            release_only: Vec::new(),
        };
        let reply = crate::service_rpc::Reply::ReadModel(Box::new(model));
        let line = serde_json::to_string(&reply).unwrap();
        assert!(
            line.contains(r#""late_blockers":{"7":null,"1899":"0.2.0"}"#),
            "{line}"
        );
        let back: crate::service_rpc::Reply = serde_json::from_str(&line).unwrap();
        assert_eq!(back, reply);
    }

    /// An optional field the reader cannot read falls back to empty; the issue, its release and
    /// its repository all still arrive.
    #[test]
    fn an_unreadable_optional_field_costs_only_that_field() {
        let mut repo = repo_with(&[]);
        repo.full_name = "o/r".into();
        let mut item = release_item(2210);
        item.labels = vec!["gitoodo".into()];
        repo.release.items = vec![item];
        let model = ReadModel {
            polled_at: None,
            repos: vec![repo],
            release_only: Vec::new(),
        };
        let reply = crate::service_rpc::Reply::ReadModel(Box::new(model));
        let mut value = serde_json::to_value(&reply).unwrap();
        value["repos"][0]["release"]["items"][0]["late_blockers"] = serde_json::json!("broken");
        value["repos"][0]["release"]["items"][0]["queue"] = serde_json::json!({"x": 1});
        let back: crate::service_rpc::Reply = serde_json::from_str(&value.to_string()).unwrap();
        let crate::service_rpc::Reply::ReadModel(back) = back else {
            panic!("not a read model: {back:?}");
        };
        assert_eq!(back.repos.len(), 1);
        let item = &back.repos[0].release.items[0];
        assert_eq!(item.number, 2210);
        assert!(item.late_blockers.is_empty());
        assert_eq!(item.queue, None);
        assert_eq!(item.labels, ["gitoodo"]);
    }

    #[test]
    fn release_items_carry_their_place_in_the_dispatchers_order() {
        // `repo.issues` is already in the dispatcher's order (`sort`): 7, 3, 5.
        let mut repo = repo_with(&[
            (7, Readiness::Ready),
            (3, Readiness::Ready),
            (5, Readiness::Blocked),
        ]);
        repo.release.items = vec![release_item(3), release_item(9)];
        repo.release.releases = vec![release::PlannedRelease {
            id: 1,
            title: "v2.0.0".into(),
            due: None,
            next: false,
            items: vec![release_item(5), release_item(7)],
            forecast: None,
        }];
        mark_queue(&mut repo);
        let places = |items: &[release::Item]| items.iter().map(|i| i.queue).collect::<Vec<_>>();
        // Issue 9 is not open (closed or merged): no place.
        assert_eq!(places(&repo.release.items), [Some(1), None]);
        assert_eq!(places(&repo.release.releases[0].items), [Some(2), Some(0)]);
    }

    fn repo_with(issues: &[(u64, Readiness)]) -> RepoModel {
        let issues: Vec<serde_json::Value> = issues
            .iter()
            .map(|(number, readiness)| {
                serde_json::json!({
                    "number": number, "title": "t", "html_url": "u", "labels": [],
                    "readiness": readiness, "dependencies": [], "cycle": false, "score": 0
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "account_id": "acc", "full_name": "o/r", "state": "active", "issues": issues
        }))
        .unwrap()
    }

    #[test]
    fn a_ready_decision_is_made_once_and_kept_while_the_issue_stays_ready() {
        let mut counter = 0;
        let mut cid = || {
            counter += 1;
            format!("c-{counter}")
        };
        let mut first = vec![repo_with(&[(1, Readiness::Ready), (2, Readiness::Blocked)])];
        let made = track_ready(&[], &mut first, 1000, &mut cid);
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].0, "acc/o/r#1");
        assert_eq!(made[0].2, None);
        // No intake reason: ready by a trusted author's complete description, not by a label.
        assert_eq!(made[0].3, ReadyVia::TrustedAuthor);
        assert_eq!(
            ReadyVia::of(Some(super::super::intake::Reason::TrustedAuthor)),
            ReadyVia::Label
        );
        let mut second = vec![repo_with(&[(1, Readiness::Ready), (2, Readiness::Ready)])];
        let made = track_ready(&first, &mut second, 5000, &mut cid);
        assert_eq!(made.len(), 1, "issue 1 keeps its decision");
        assert_eq!(
            (made[0].0.as_str(), made[0].2),
            ("acc/o/r#2", Some(Readiness::Blocked))
        );
        let kept = second[0].issues.iter().find(|i| i.number == 1).unwrap();
        assert_eq!(
            kept.ready,
            Some(ReadyDecision {
                cid: "c-1".into(),
                since_ms: 1000
            })
        );
        let mut third = vec![repo_with(&[(1, Readiness::InProgress)])];
        assert!(track_ready(&second, &mut third, 9000, &mut cid).is_empty());
        assert_eq!(third[0].issues[0].ready, None);
    }

    #[test]
    fn linked_pulls_pick_the_lowest_pull_per_issue_and_serialize_for_the_app() {
        let pull = |number: u64, linked: &[u64]| crate::model::PullStatus {
            head_branch: String::new(),
            draft: false,
            fork: false,
            body: String::new(),
            labels: Vec::new(),
            author: String::new(),
            by_orchestrator: false,
            author_gone: false,
            outside_care: false,
            orphan: None,
            number,
            title: String::new(),
            html_url: format!("https://f/o/r/pulls/{number}"),
            linked_issues: linked.to_vec(),
            checks: crate::model::ChecksState::None,
            failed_checks: Vec::new(),
            mergeable: crate::model::Mergeable::Unknown,
            updated_at: None,
        };
        let map = linked_pulls(&[pull(9, &[3]), pull(5, &[3, 4]), pull(7, &[])]);
        assert_eq!(map.len(), 2);
        assert_eq!(map[&3].number, 5);
        assert_eq!(map[&4].html_url, "https://f/o/r/pulls/5");
        let json = serde_json::to_value(&map[&3]).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"number": 5, "html_url": "https://f/o/r/pulls/5", "auto_merge": false})
        );
        // Older dispatchers send no flag; it reads as off.
        let old: LinkedPull =
            serde_json::from_value(serde_json::json!({"number": 1, "html_url": "u"})).unwrap();
        assert!(!old.auto_merge);
    }

    fn set(labels: &[&str]) -> BTreeSet<String> {
        labels.iter().map(|l| (*l).to_owned()).collect()
    }

    fn key(repo: &str, n: u64) -> Key {
        (repo.to_owned(), n)
    }

    fn graph(nodes: &[(Key, bool, &[Key])]) -> BTreeMap<Key, Node> {
        nodes
            .iter()
            .map(|(k, open, deps)| {
                (
                    k.clone(),
                    Node {
                        open: *open,
                        deps: deps
                            .iter()
                            .map(|d| (d.clone(), dep_graph::Origin::Body))
                            .collect(),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn dependency_resolution_table() {
        let a = key("o/r", 1);
        let b = key("o/r", 2);
        let c = key("o/other", 3);
        let missing = key("o/r", 99);
        let cases: Vec<(&str, BTreeMap<Key, Node>, Resolution)> = vec![
            (
                "no deps",
                graph(&[(a.clone(), true, &[])]),
                Resolution::Clear,
            ),
            (
                "open dep",
                graph(&[
                    (a.clone(), true, std::slice::from_ref(&b)),
                    (b.clone(), true, &[]),
                ]),
                Resolution::Blocked,
            ),
            (
                "closed dep",
                graph(&[
                    (a.clone(), true, std::slice::from_ref(&b)),
                    (b.clone(), false, &[]),
                ]),
                Resolution::Clear,
            ),
            (
                "missing dep fails closed",
                graph(&[(a.clone(), true, &[missing])]),
                Resolution::Blocked,
            ),
            (
                "cross-repo open dep",
                graph(&[
                    (a.clone(), true, std::slice::from_ref(&c)),
                    (c.clone(), true, &[]),
                ]),
                Resolution::Blocked,
            ),
            (
                "cross-repo closed dep",
                graph(&[
                    (a.clone(), true, std::slice::from_ref(&c)),
                    (c.clone(), false, &[]),
                ]),
                Resolution::Clear,
            ),
            (
                "self dependency",
                graph(&[(a.clone(), true, std::slice::from_ref(&a))]),
                Resolution::Cycle,
            ),
            (
                "A to B to A",
                graph(&[
                    (a.clone(), true, std::slice::from_ref(&b)),
                    (b.clone(), true, std::slice::from_ref(&a)),
                ]),
                Resolution::Cycle,
            ),
            (
                "cycle through a closed issue is no cycle",
                graph(&[
                    (a.clone(), true, std::slice::from_ref(&b)),
                    (b.clone(), false, std::slice::from_ref(&a)),
                ]),
                Resolution::Clear,
            ),
            (
                "unknown issue",
                graph(&[(b.clone(), true, &[])]),
                Resolution::Clear,
            ),
        ];
        for (name, g, want) in cases {
            assert_eq!(dep_graph::resolve(&g, &a).resolution(), want, "{name}");
        }
    }

    #[test]
    fn score_table() {
        let w = ScoreWeights::default();
        let cases: &[(&str, &[&str], i64, i64)] = &[
            ("default p2", &[], 0, 100),
            ("p0", &["priority:p0"], 0, 1000),
            ("p1", &["priority:p1"], 0, 300),
            ("p3", &["priority:p3"], 0, 30),
            (
                "best priority wins",
                &["priority:p3", "priority:p1"],
                0,
                300,
            ),
            ("bug without priority counts as p1", &["typ:bug"], 0, 300),
            ("plain bug label", &["bug"], 0, 300),
            ("feature keeps the default", &["typ:feature"], 0, 100),
            ("task keeps the default", &["typ:aufgabe"], 0, 100),
            (
                "chosen priority beats the type",
                &["typ:bug", "priority:p3"],
                0,
                30,
            ),
            ("age per hour", &[], 24, 124),
            ("negative age ignored", &[], -5, 100),
            ("boost", &["boost"], 0, 600),
            ("release bonus", &["release:next"], 0, 300),
            ("release:später adds nothing", &["release:später"], 0, 100),
            (
                "everything",
                &["priority:p0", "boost", "release:next"],
                10,
                1710,
            ),
        ];
        for (name, labels, age, want) in cases {
            let actual: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
            // The scope (see `release::scope`) decides; here it is the label.
            let in_release = labels.contains(&"release:next").then_some(None);
            assert_eq!(
                score(&w, &actual, &set(labels), *age, in_release),
                *want,
                "{name}"
            );
        }
        assert_eq!(
            score(&w, &[], &set(&[]), 0, Some(None)),
            300,
            "dependency bonus"
        );
        assert_eq!(
            score(&w, &[], &set(&["release:next"]), 0, None),
            100,
            "planning off for the repo"
        );
        let custom = ScoreWeights {
            p2: 7,
            age_per_hour: 2,
            ..ScoreWeights::default()
        };
        assert_eq!(
            score(&custom, &[], &set(&[]), 3, None),
            13,
            "custom weights"
        );
        let labels = |names: &[&str]| names.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        assert!(boosted(&w, &labels(&["Boost"])), "boost label ignores case");
        assert!(!boosted(&w, &labels(&["priority:p0"])), "no boost label");
    }

    /// The score examples of `docs/orchestrator/queue-order.md` ("Worked example: four issues of
    /// one repository" and "The same issue at other due dates"), default weights; keep both in
    /// step.
    #[test]
    fn docs_queue_order_score_examples() {
        let w = ScoreWeights::default();
        let names = |l: &[&str]| l.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        // (number, labels, age in hours, in the next release: due in days)
        type Example<'a> = (u64, &'a [&'a str], i64, Option<Option<i64>>);
        let issues: [Example; 4] = [
            (101, &["typ:feature"], 72, None),
            (102, &["typ:bug"], 2, None),
            (103, &["priority:p2"], 30, Some(Some(1))),
            (104, &["priority:p3", "boost"], 10, None),
        ];
        let mut scored: Vec<(bool, i64, u64)> = issues
            .iter()
            .map(|(number, labels, age, release)| {
                let points = score(&w, &names(labels), &set(labels), *age, *release);
                let first = goes_first(release.is_some(), boosted(&w, &names(labels)));
                (first, points, *number)
            })
            .collect();
        assert_eq!(
            scored.iter().map(|s| s.1).collect::<Vec<_>>(),
            [172, 302, 330, 540]
        );
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        assert_eq!(
            scored.iter().map(|s| s.2).collect::<Vec<_>>(),
            [104, 103, 102, 101]
        );
        // #103 at other due dates.
        for (due, want) in [
            (None, 330),
            (Some(30), 180),
            (Some(13), 191),
            (Some(7), 260),
            (Some(2), 318),
            (Some(1), 330),
            (Some(0), 330),
            (Some(-2), 330),
        ] {
            assert_eq!(
                score(&w, &[], &set(&["priority:p2"]), 30, Some(due)),
                want,
                "{due:?}"
            );
        }
    }

    /// A p2 issue of the next release by its release's due distance (#1850), default weights:
    /// 100 for p2 plus the bonus of the due-date curve.
    #[test]
    fn score_by_release_due_distance() {
        let w = ScoreWeights::default();
        for (name, release, want) in [
            ("not in the release", None, 100),
            ("no due date", Some(None), 300),
            ("30 days", Some(Some(30)), 150),
            ("7 days", Some(Some(7)), 230),
            ("1 day", Some(Some(1)), 300),
            ("today", Some(Some(0)), 300),
            ("overdue", Some(Some(-4)), 300),
        ] {
            assert_eq!(score(&w, &[], &set(&[]), 0, release), want, "{name}");
        }
    }

    #[test]
    fn readiness_table() {
        use Readiness::*;
        use Resolution::{Blocked as DepBlocked, Clear, Cycle};
        let cases: &[(&str, &[&str], Resolution, bool, Readiness)] = &[
            ("trusted author", &[], Clear, true, Ready),
            ("untrusted author waits", &[], Clear, false, NeedsApproval),
            ("approved by label", &["ready"], Clear, false, Ready),
            ("open dependency", &["ready"], DepBlocked, true, Blocked),
            ("blocked label", &["blocked"], Clear, true, Blocked),
            ("cycle", &["ready"], Cycle, true, NeedsClarification),
            // Set by hand (marketcrow, #1511): a worker clarifies it first.
            (
                "clarification label",
                &["needs-clarification", "ready"],
                Clear,
                false,
                Ready,
            ),
            (
                "clarification label, untrusted",
                &["needs-clarification"],
                Clear,
                false,
                NeedsApproval,
            ),
            (
                "needs human beats blocked",
                &["needs-human"],
                DepBlocked,
                true,
                NeedsHuman,
            ),
            ("stalled", &["stalled", "ready"], Clear, true, Stalled),
            // A question on a stuck issue (#1535): it waits for the answer, it is not stuck.
            (
                "needs human beats stalled",
                &["stalled", "needs-human"],
                Clear,
                true,
                NeedsHuman,
            ),
            (
                "in progress",
                &["in-progress", "ready"],
                Clear,
                true,
                InProgress,
            ),
            ("in review", &["in-review"], Clear, true, InReview),
            // An approval/review question or veto on a waiting PR (#2415): the human must act even
            // while `in-review` stays on the issue so an answer keeps it in review.
            (
                "needs human beats in review",
                &["in-review", "needs-human"],
                Clear,
                true,
                NeedsHuman,
            ),
            ("extern never dispatched", &["extern"], Clear, true, Held),
            // #1816: `prd` is no hold; an umbrella waits for its children as dependencies.
            ("legacy prd is a normal issue", &["prd"], Clear, true, Ready),
            (
                "umbrella waits for its children",
                &["prd"],
                DepBlocked,
                true,
                Blocked,
            ),
        ];
        for (name, labels, dep, trusted, want) in cases {
            assert_eq!(readiness(&set(labels), *dep, *trusted), *want, "{name}");
        }
    }
}
