//! Single daemon writer: fresh forge reads, serialized mutations and forge-backed fencing.

pub mod acting;
pub mod activation;
pub mod adoption;
pub mod answer_marks;
pub mod answered;
pub mod assignment;
pub mod blocked;
pub mod brief;
pub mod catalog;
mod close_texts;
pub mod config;
pub mod config_write;
pub mod cycle;
mod cycle_texts;
pub mod dep_graph;
pub mod dependencies;
pub mod dispatch;
pub mod dispatch_settings;
pub mod findings;
pub mod follow_up;
pub mod gate;
pub mod halt;
pub mod host_labels;
pub mod host_rename;
mod hygiene;
pub mod intake;
mod intake_texts;
pub mod label_relief;
mod lease_texts;
pub mod local_host;
pub mod needs;
mod note_texts;
pub mod orphans;
pub mod prepare;
pub mod published;
pub mod read_model;
pub mod recovery;
pub mod release;
pub mod release_deps;
pub mod release_edit;
pub mod release_forecast;
pub mod release_remove;
pub mod release_run;
pub mod release_templates;
pub mod split;
#[cfg(test)]
mod tests;
pub mod trust;
pub mod umbrella;
pub mod version;

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{Issue, IssueKind, Repo};
use crate::work_key::{WorkItem, WorkKey};
use config::{Config, RepoConfig};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use time::OffsetDateTime;

#[derive(Clone)]
pub struct Target {
    pub adapter: std::sync::Arc<dyn ForgeAdapter>,
    pub repo: Repo,
    pub config: RepoConfig,
    /// Logins besides the adapter's current user whose lease comments still count (#764): the
    /// repo's own account and the earlier orchestrator accounts of its forge host
    /// ([`acting::known_writers`]). A lease written before an account switch stays readable; a
    /// lease comment by anyone else is ignored.
    pub writers: Vec<String>,
    /// Who the account's questions go to ([`crate::addressee::asked_login`], #1511); `None`
    /// where nobody is known (then a question names the issue's author).
    pub asked: Option<String>,
}

impl Target {
    /// The branches of this repository's work are measured against ([`crate::repo_branches`],
    /// #2712), through the shared cache. No fallback on a fixed name: where none can be
    /// determined the caller does nothing that depends on it.
    ///
    /// # Errors
    /// The [`Reason`](crate::repo_branches::Reason) when the target branch is unknown.
    pub async fn branches(
        &self,
    ) -> Result<crate::repo_branches::Branches, crate::repo_branches::Reason> {
        crate::repo_branches::shared()
            .resolve(
                self.adapter.as_ref(),
                &self.config.account_id,
                &self.repo,
                self.config.integration_branch.as_deref(),
                self.config.release_branch.as_deref(),
            )
            .await
    }

    /// The target branch of this repository, or `None` when it cannot be determined now.
    pub async fn target_branch(&self) -> Option<String> {
        self.branches().await.ok().map(|b| b.target)
    }

    /// The target branch a maintainer gave the issue `item` itself (#2762,
    /// [`crate::repo_branches::TARGET_LABEL`]); `None` for a pull request and an issue without
    /// one.
    ///
    /// # Errors
    /// The issue cannot be read, or its label names no branch of the forge: the repository's
    /// target branch never stands in then.
    pub async fn issue_target(
        &self,
        item: crate::work_key::WorkItem,
    ) -> Result<Option<String>, String> {
        let crate::work_key::WorkItem::Issue(number) = item else {
            return Ok(None);
        };
        let issue = match self
            .adapter
            .get_issue(&self.repo, number, crate::model::IssueKind::Issue)
            .await
        {
            Ok(issue) => issue,
            Err(crate::forge::ForgeError::NotFound) => return Ok(None),
            Err(e) => return Err(format!("the issue's target branch cannot be read: {e}")),
        };
        let Some(branch) = crate::repo_branches::labelled_target(&issue.labels)? else {
            return Ok(None);
        };
        match self.adapter.branch_head(&self.repo, branch).await {
            Ok(Some(_)) => Ok(Some(branch.to_owned())),
            Ok(None) => Err(format!(
                "the issue's target branch `{branch}` does not exist on the forge"
            )),
            Err(e) => Err(format!("the issue's target branch cannot be read: {e}")),
        }
    }

    /// The target branch of `item`: its own ([`Self::issue_target`]), else the repository's;
    /// `None` when it cannot be determined now.
    pub async fn target_branch_of(&self, item: crate::work_key::WorkItem) -> Option<String> {
        match self.issue_target(item).await {
            Ok(Some(branch)) => Some(branch),
            Ok(None) => self.target_branch().await,
            Err(_) => None,
        }
    }

    /// The deciders of an issue with `labels` here: the routing, the `human`, the asked login.
    #[must_use]
    pub fn deciders(&self, labels: &[String]) -> crate::addressee::Deciders {
        crate::addressee::Deciders::of(Some(&self.config), labels, self.asked.as_deref())
    }
}

/// Whether `author` is one of Gitoodo's write logins: `actor` (the account writing now) or one of
/// `writers` (#764). Lease comments by other users are never read, so nobody can fake a lease.
#[must_use]
pub fn wrote_as_gitoodo(author: &str, actor: &str, writers: &[String]) -> bool {
    author.eq_ignore_ascii_case(actor) || writers.iter().any(|w| w.eq_ignore_ascii_case(author))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub id: String,
    pub worker: String,
    pub host: String,
    /// Work key (`account/owner/name#N` for an issue or `account/owner/name!N` for a pull/merge
    /// request).
    pub work: WorkKey,
    pub expires_at: OffsetDateTime,
    pub completed: bool,
    /// Taken back right after the claim because another dispatcher claimed the issue first
    /// (compare-and-confirm, [`Writer::next`]). A withdrawn lease never holds its issue.
    pub withdrawn: bool,
    /// The name of the machine whose Gitoodo took the lease, for a worker on itself (`host`
    /// `local`) or on one of its satellites, so an install can tell its own leases from those
    /// of other machines (#337). `None` in leases of older versions (before 2026-11-19 also for
    /// workers on a satellite).
    pub origin: Option<String>,
}

/// Wire representation of [`Lease`]: carries `work` (`account/owner/name#N` or `!N`), keeps
/// `account_id` and `repo` and writes `issue` for issue leases so older versions keep reading
/// them; reads older lease comments that only have `account_id`, `repo` and `issue` as issue
/// keys.
#[derive(Serialize, Deserialize)]
struct LeaseWire {
    id: String,
    worker: String,
    host: String,
    #[serde(default)]
    account_id: String,
    #[serde(default)]
    repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    work: Option<WorkKey>,
    #[serde(with = "time::serde::rfc3339")]
    expires_at: OffsetDateTime,
    completed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    withdrawn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
}

impl Serialize for Lease {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        LeaseWire {
            id: self.id.clone(),
            worker: self.worker.clone(),
            host: self.host.clone(),
            account_id: self.work.account.clone(),
            repo: self.work.repo.clone(),
            issue: self.work.issue_number(),
            work: Some(self.work.clone()),
            expires_at: self.expires_at,
            completed: self.completed,
            withdrawn: self.withdrawn,
            origin: self.origin.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Lease {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = LeaseWire::deserialize(deserializer)?;
        let work = match wire.work {
            Some(work) => work,
            None => {
                let number = wire
                    .issue
                    .ok_or_else(|| serde::de::Error::missing_field("work"))?;
                if wire.account_id.is_empty() || wire.repo.is_empty() {
                    return Err(serde::de::Error::missing_field("account_id/repo"));
                }
                WorkKey::issue(wire.account_id, wire.repo, number)
            }
        };
        Ok(Self {
            id: wire.id,
            worker: wire.worker,
            host: wire.host,
            work,
            expires_at: wire.expires_at,
            completed: wire.completed,
            withdrawn: wire.withdrawn,
            origin: wire.origin,
        })
    }
}

impl Lease {
    #[must_use]
    pub fn account_id(&self) -> &str {
        &self.work.account
    }

    #[must_use]
    pub fn repo(&self) -> &str {
        &self.work.repo
    }

    #[must_use]
    pub const fn item(&self) -> WorkItem {
        self.work.item
    }

    #[must_use]
    pub const fn number(&self) -> u64 {
        self.work.number()
    }

    #[must_use]
    pub const fn kind(&self) -> IssueKind {
        self.work.kind()
    }

    /// Whether the lease ran out at `now`. The one expiry rule: [`validate_lease`] refuses an
    /// expired lease, and the read model no longer counts it as work in progress.
    #[must_use]
    pub fn expired(&self, now: OffsetDateTime) -> bool {
        now >= self.expires_at
    }

    /// Whether the lease still holds its issue at `now`: not completed, not expired, and the
    /// issue (canonical `labels`) still carries a status the lease owns ([`status_owned`]). An
    /// issue flagged `stalled` or `needs-human`, or sent back to `ready`, is no longer held.
    #[must_use]
    pub fn holds(&self, labels: &std::collections::BTreeSet<String>, now: OffsetDateTime) -> bool {
        !self.completed && !self.expired(now) && status_owned(labels)
    }
}

/// Whether an issue with these canonical labels still has a status a lease owns: in progress or
/// in review. [`Writer::done`] refuses a lease whose issue lost it.
#[must_use]
pub fn status_owned(labels: &std::collections::BTreeSet<String>) -> bool {
    labels.contains(catalog::IN_PROGRESS) || labels.contains(catalog::IN_REVIEW)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub lease: Lease,
    pub issue: Issue,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("lease belongs to another worker")]
    ForeignLease,
    #[error("lease has expired; the issue remains reserved until reconciled")]
    ExpiredLease,
    #[error("lease is unknown or has been superseded")]
    StaleLease,
    #[error("worker and host must be nonempty single-line identifiers")]
    InvalidWorker,
    #[error("issue no longer has a status owned by this lease")]
    StatusChanged,
    #[error(transparent)]
    Forge(#[from] ForgeError),
}

impl Error {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ForeignLease => "foreign_lease",
            Self::ExpiredLease => "expired_lease",
            Self::StaleLease => "stale_lease",
            Self::InvalidWorker => "invalid_worker",
            Self::StatusChanged => "status_changed",
            Self::Forge(
                ForgeError::Server { .. }
                | ForgeError::Unreachable
                | ForgeError::RateLimited { .. },
            ) => "forge_unavailable",
            Self::Forge(_) => "forge_error",
        }
    }
}

const AUDIT: &str = "<!-- gitoodo:lease v1\n";
static SEQUENCE: AtomicU64 = AtomicU64::new(0);
/// Allowance for request latency when the claim decides which lease comments belong to the
/// same race: comments posted up to this long before the issue was read as ready still count.
const CLAIM_SKEW: std::time::Duration = std::time::Duration::from_secs(10);

/// The lease comments of one work item by Gitoodo's own logins, oldest first: `(comment, lease)`.
fn trusted_leases<'c>(
    comments: &'c [crate::model::Comment],
    actor: &str,
    writers: &[String],
    repo: &str,
    item: WorkItem,
) -> Vec<(&'c crate::model::Comment, Lease)> {
    comments
        .iter()
        .filter(|c| wrote_as_gitoodo(&c.author, actor, writers))
        .filter_map(|c| parse_audit(&c.body).map(|l| (c, l)))
        .filter(|(_, l)| l.work.repo == repo && l.work.item == item)
        .collect()
}

/// The lease that currently speaks for the issue: the newest lease comment whose lease was not
/// withdrawn (a withdrawal names the lease id it takes back).
#[must_use]
pub fn current_lease<'a>(
    leases: impl DoubleEndedIterator<Item = &'a Lease> + Clone,
) -> Option<&'a Lease> {
    let withdrawn: std::collections::HashSet<&str> = leases
        .clone()
        .filter(|l| l.withdrawn)
        .map(|l| l.id.as_str())
        .collect();
    leases.rev().find(|l| !withdrawn.contains(l.id.as_str()))
}

/// Outcome of the compare-and-confirm step of a claim.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Race {
    /// Our lease comment is the oldest active one of this race.
    Won,
    /// An older active lease comment of the race exists; its author is given.
    Lost { winner: String },
}

/// Decides the claim race from a fresh read of the comments (pure). Contenders are Gitoodo's
/// active (not completed, not withdrawn, not expired) lease comments posted no earlier than
/// `window` before our own comment `own` (forge clock): earlier ones belong to an earlier,
/// released round of the issue. A lease this process posted itself is no contender either: one
/// writer claims an issue at a time, so it is the parked round of a worker that asked a question
/// and was answered within the window. The oldest contender (lowest comment id) wins.
fn decide_race(
    leases: &[(&crate::model::Comment, Lease)],
    own: &crate::model::Comment,
    own_lease: &Lease,
    window: time::Duration,
    now: OffsetDateTime,
) -> Race {
    let withdrawn: std::collections::HashSet<&str> = leases
        .iter()
        .filter(|(_, l)| l.withdrawn)
        .map(|(_, l)| l.id.as_str())
        .collect();
    let earliest = own.created_at - window;
    leases
        .iter()
        .filter(|(c, l)| {
            c.id != own.id
                && c.id < own.id
                && c.created_at >= earliest
                && !l.completed
                && !l.withdrawn
                && !l.expired(now)
                && !withdrawn.contains(l.id.as_str())
                && !(c.author.eq_ignore_ascii_case(&own.author) && same_process(l, own_lease))
        })
        .min_by_key(|(c, _)| c.id)
        .map_or(Race::Won, |(c, _)| Race::Lost {
            winner: c.author.clone(),
        })
}

/// Whether two leases were posted by the same process of the same install: same account, host
/// and origin, and the same process id inside the lease id (`issue-nanos-pid-seq`).
fn same_process(a: &Lease, b: &Lease) -> bool {
    let pid = |l: &Lease| l.id.split('-').nth(2).map(str::to_owned);
    a.work.account == b.work.account
        && a.host == b.host
        && a.origin == b.origin
        && pid(a).is_some()
        && pid(a) == pid(b)
}

/// One instance per daemon, shared by ALL next/done and maintenance requests. Forges offer no
/// compare-and-swap on labels, so the check that decides a write and the write hold the gate of
/// the issue's repository ([`gate::Gate`], #1422). Long reads run without it (#2316): a claim
/// chooses, a completion finds its lease and a reconcile pass reads, then each reads the issue
/// again under the gate before it writes.
#[derive(Default)]
pub struct Writer {
    gate: gate::Gate,
    /// Where the global switch lives (`control.json`); `None` disables the switch (tests, CLI).
    state_dir: Option<std::path::PathBuf>,
    /// The milestones per repository and when they were read ([`NEXT_RELEASE_TTL`]),
    /// so a dispatch does not read the milestones again (release management rule 12).
    next_releases: std::sync::Mutex<NextReleases>,
    /// The open issues in each repository's release focus as the last read model saw them, with
    /// every dependency the forge and the comments record (#1442, [`Self::note_focus`]).
    focus_seen: std::sync::Mutex<FocusSeen>,
    /// The open parts whose parent does not wait for them, because they wait for the parent
    /// themselves (#2109), as the last read model found them ([`Self::note_focus`]).
    cycle_parts: std::sync::Mutex<CycleParts>,
    /// Who answers triage calls (`crate::triage`); `None` switches triage off (tests, CLI).
    triage: Option<std::sync::Arc<dyn crate::triage::agent::Agent>>,
}

/// What a read of a repository's milestones says about its releases.
#[derive(Debug, Clone, Default)]
struct Releases {
    /// The next release milestone ([`release::next_release`]).
    next: Option<u64>,
    /// The open release milestones ([`release::release_ids`]).
    open: Vec<(u64, String)>,
    /// The next release's due date as `YYYY-MM-DD`, when set (#1850).
    due: Option<String>,
}

impl Releases {
    fn of(milestones: &[crate::forge::maintenance::Milestone]) -> Self {
        Self {
            next: release::next_release(milestones),
            open: release::release_ids(milestones),
            due: release::next_due(milestones, release::next_release(milestones)),
        }
    }
}

/// `account/owner/repo` -> (read at, its milestones).
type NextReleases = std::collections::HashMap<
    String,
    (
        std::time::Instant,
        Vec<crate::forge::maintenance::Milestone>,
    ),
>;

/// `account/owner/repo` -> (noted at, the issues the last read model noted for a claim).
type FocusSeen = std::collections::HashMap<String, (std::time::Instant, Noted)>;

/// `account/owner/repo` -> (noted at, parent -> the open parts it does not wait for, #2109).
type CycleParts = std::collections::HashMap<
    String,
    (
        std::time::Instant,
        std::collections::BTreeMap<u64, BTreeSet<u64>>,
    ),
>;

/// The open issues a read model let start in one focused repository ([`Writer::note_focus`]).
#[derive(Debug, Clone, Default)]
struct Noted {
    /// In focus, with the dependencies only the model knows.
    focus: BTreeSet<u64>,
    /// In no release, let in while the focus overflows ([`release::Focus::overflow`]): they go
    /// after every issue in focus a claim can start.
    overflow: BTreeSet<u64>,
}

/// How long the focus a read model noted counts for a claim ([`Writer::note_focus`]): a few
/// polls, so one slow poll does not drop the dependencies only the model knows.
pub const FOCUS_SEEN_TTL: std::time::Duration =
    std::time::Duration::from_secs(3 * crate::store::settings::DEFAULT_POLL_SECS);

/// How long a repository's next release milestone is reused by the dispatcher: the default sync
/// interval. Each reconcile pass refreshes it from the milestones it reads anyway, and a pass
/// that creates a milestone drops it, so a dispatch between two polls reads no milestones; a
/// milestone changed in the app shows after the poll the app triggers, at the latest after this.
pub const NEXT_RELEASE_TTL: std::time::Duration =
    std::time::Duration::from_secs(crate::store::settings::DEFAULT_POLL_SECS);

fn release_key(target: &Target) -> String {
    repo_key(target)
}

/// `account/owner/name` of `target`: its key in the writer's [`gate::Gate`] and caches.
fn repo_key(target: &Target) -> String {
    format!("{}/{}", target.config.account_id, target.repo.full_name)
}

impl Writer {
    /// A writer that honours the global pause switch stored in `state_dir`.
    pub fn for_state_dir(state_dir: std::path::PathBuf) -> Self {
        Self {
            gate: gate::Gate::default(),
            state_dir: Some(state_dir),
            next_releases: std::sync::Mutex::default(),
            focus_seen: std::sync::Mutex::default(),
            cycle_parts: std::sync::Mutex::default(),
            triage: None,
        }
    }

    /// Notes the release focus of the repositories in a freshly built read model
    /// (#1442): the open issues the autopilot may start on, with the dependencies the model
    /// found in comments and on the forge, which a claim does not read. A repository whose focus
    /// is inactive is forgotten.
    pub fn note_focus(&self, models: &[read_model::RepoModel]) {
        self.note_cycle_parts(models);
        let mut seen = self
            .focus_seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        for model in models {
            let key = format!("{}/{}", model.account_id, model.full_name);
            let focus = &model.release.focus;
            if focus.active {
                let mut noted = Noted::default();
                for issue in model.issues.iter().filter(|i| !i.outside_focus) {
                    if focus.overflow && !focus.issues.contains(&issue.number) {
                        noted.overflow.insert(issue.number);
                    } else {
                        noted.focus.insert(issue.number);
                    }
                }
                seen.insert(key, (now, noted));
            } else {
                seen.remove(&key);
            }
        }
    }

    /// Notes the open parts each parent does not wait for (#2109,
    /// [`read_model::IssueModel::cycle_parts`]), for the claims until the next polls.
    fn note_cycle_parts(&self, models: &[read_model::RepoModel]) {
        let mut seen = self
            .cycle_parts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = std::time::Instant::now();
        for model in models {
            let parts: std::collections::BTreeMap<u64, BTreeSet<u64>> = model
                .issues
                .iter()
                .filter(|i| !i.cycle_parts.is_empty())
                .map(|i| (i.number, i.cycle_parts.iter().copied().collect()))
                .collect();
            seen.insert(
                format!("{}/{}", model.account_id, model.full_name),
                (now, parts),
            );
        }
    }

    /// `parts` without the ones the last read model found waiting for their parent (#2109),
    /// while that model is fresh ([`FOCUS_SEEN_TTL`]); without one each parent waits for all of
    /// its open parts.
    fn without_cycle_parts(
        &self,
        target: &Target,
        mut parts: std::collections::BTreeMap<u64, BTreeSet<u64>>,
    ) -> std::collections::BTreeMap<u64, BTreeSet<u64>> {
        let seen = self
            .cycle_parts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some((_, noted)) = seen
            .get(&release_key(target))
            .filter(|(at, _)| at.elapsed() < FOCUS_SEEN_TTL)
        else {
            return parts;
        };
        for (parent, skip) in noted {
            if let Some(open) = parts.get_mut(parent) {
                open.retain(|p| !skip.contains(p));
            }
        }
        parts
    }

    /// The open issues the last read model noted for `target`, while fresh.
    fn focus_noted(&self, target: &Target) -> Noted {
        self.focus_seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&release_key(target))
            .filter(|(at, _)| at.elapsed() < FOCUS_SEEN_TTL)
            .map(|(_, issues)| issues.clone())
            .unwrap_or_default()
    }

    /// The writer with triage calls answered by `agent` (`crate::triage`).
    #[must_use]
    pub fn with_triage(mut self, agent: std::sync::Arc<dyn crate::triage::agent::Agent>) -> Self {
        self.triage = Some(agent);
        self
    }

    /// The triage pass of `target` (`crate::triage::pass`), only while nothing is paused; its
    /// forge writes hold the writer's gate, its model calls do not; the classifier runs it before [`Self::reconcile`], so a new issue
    /// is triaged before the intake marks it ready. `None` when triage did not run. A failed
    /// read is logged and ends only this pass.
    pub async fn triage(
        &self,
        target: &Target,
        config: &Config,
        ai: &crate::store::settings::AiConfig,
    ) -> Option<crate::triage::pass::Summary> {
        let agent = self.triage.as_deref()?;
        let state_dir = self.state_dir.as_deref()?;
        if !crate::triage::pass::enabled(target) {
            return None;
        }
        if self.paused(config) {
            return None;
        }
        let ctx = crate::triage::pass::Context {
            agent,
            ai,
            state_dir,
            now: time::OffsetDateTime::now_utc(),
            gate: Some(&self.gate),
        };
        match crate::triage::pass::run(target, config, &ctx).await {
            Ok(summary) => Some(summary),
            Err(err) => {
                tracing::warn!(
                    event = crate::triage::event::WRITE_FAILED,
                    component = "triage",
                    repo = %target.repo.full_name,
                    step = "read",
                    error = %err,
                    "triage pass failed"
                );
                None
            }
        }
    }

    fn next_releases(&self) -> std::sync::MutexGuard<'_, NextReleases> {
        self.next_releases
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Remembers the milestones of `target` as just read (by the reconcile pass), or forgets them
    /// (`None`: the pass wrote a milestone or read none).
    fn note_milestones(
        &self,
        target: &Target,
        milestones: Option<&[crate::forge::maintenance::Milestone]>,
    ) {
        let key = release_key(target);
        match milestones {
            Some(list) => {
                self.next_releases()
                    .insert(key, (std::time::Instant::now(), list.to_vec()));
            }
            None => {
                self.next_releases().remove(&key);
            }
        }
    }

    /// Drops what is remembered of the milestones of `target`; call after a milestone write in
    /// this process, so the next dispatch reads them again.
    pub fn forget_milestones(&self, target: &Target) {
        self.note_milestones(target, None);
    }

    /// The releases of `target` (the next release milestone, [`release::next_release`], and the
    /// open ones) without the ones published already ([`published`], #2990), from the milestones
    /// reused for [`NEXT_RELEASE_TTL`]. A failed read gives `None` this round and is not
    /// remembered: the queue order then knows only the label and the scope, and a release focus
    /// starts nothing in the repository (#1442).
    async fn releases_of(&self, target: &Target, config: &Config) -> Option<Releases> {
        let milestones = self.milestones_of(target).await?;
        let prefix = config
            .version_config(&target.config.account_id, &target.repo.full_name)
            .tag_prefix;
        let out =
            published::published(target.adapter.as_ref(), &target.repo, &prefix, &milestones).await;
        Some(Releases::of(&published::upcoming(&milestones, &out)))
    }

    async fn milestones_of(
        &self,
        target: &Target,
    ) -> Option<Vec<crate::forge::maintenance::Milestone>> {
        let key = release_key(target);
        if let Some((at, milestones)) = self.next_releases().get(&key)
            && at.elapsed() < NEXT_RELEASE_TTL
        {
            return Some(milestones.clone());
        }
        match target.adapter.milestones(&target.repo).await {
            Ok(milestones) => {
                self.note_milestones(target, Some(&milestones));
                Some(milestones)
            }
            Err(err) => {
                tracing::warn!(event = "orchestrator.milestones_error", repo = %target.repo.full_name, error = %err, "next release unknown this round");
                None
            }
        }
    }

    /// True while the maintainer has paused all automation (spec 5.7): the emergency stop
    /// (`halted` in `config`) or the older pause in `control.json`.
    pub fn paused(&self, config: &Config) -> bool {
        config.halted
            || self
                .state_dir
                .as_deref()
                .is_some_and(|dir| crate::control::ControlState::load(dir).paused)
    }

    pub async fn next(
        &self,
        targets: &[Target],
        config: &Config,
        worker: &str,
        host: &str,
    ) -> Result<Option<Assignment>, Error> {
        self.next_on(targets, config, worker, host, None).await
    }

    /// Like [`Writer::next`], but also skips issues whose `os:` label does not name `os`
    /// (the operating system of `host`; `None` = unknown, no `os:` check).
    pub async fn next_on(
        &self,
        targets: &[Target],
        config: &Config,
        worker: &str,
        host: &str,
        os: Option<&str>,
    ) -> Result<Option<Assignment>, Error> {
        self.next_lacking(targets, config, (worker, host), os, &[])
            .await
    }

    /// The release order and focus of `target` for a claim: the issues that go first in the
    /// queue, the release focus, the issues in focus the last read model noted and the next
    /// release's due date (#1850).
    ///
    /// The same order as the read model's queue, so the app's queue head is the issue the
    /// dispatcher takes (#962): the next release first (release management rule 12), then the
    /// score (spec 7.1 item 4). A milestone list that cannot be read leaves only the label and
    /// the scope; the queue never stops for it. The milestones are reused from the last
    /// reconcile pass or read at most once per `NEXT_RELEASE_TTL`. The release focus (#1442)
    /// limits new workers to the chosen release and every issue it depends on: the dependency
    /// lines read here, the open split `parts` of each parent (#1012), and those in comments and
    /// on the forge that the last read model found ([`Self::note_focus`]). An issue of another
    /// release never starts ([`release::Focus::admits_noted`]).
    async fn release_order(
        &self,
        target: &Target,
        items: &[crate::forge::maintenance::ManagedIssue],
        parts: &std::collections::BTreeMap<u64, BTreeSet<u64>>,
        config: &Config,
    ) -> (BTreeSet<u64>, release::Focus, Noted, Option<String>) {
        if !target.config.releases {
            return (
                BTreeSet::new(),
                release::Focus::default(),
                Noted::default(),
                None,
            );
        }
        let mut inputs = release::inputs_of(items, &target.repo, &config.profile);
        for input in &mut inputs {
            if let Some(open) = parts.get(&input.number) {
                input.dependencies.extend(open);
            }
        }
        let releases = self.releases_of(target, config).await;
        let next = releases.as_ref().and_then(|r| r.next);
        let focus = release::focus(
            &target.config.release_focus,
            &inputs,
            next,
            releases.as_ref().map(|r| r.open.as_slice()),
        )
        .allowing_overflow(target.config.release_focus_overflow)
        .admitting(&target.config.release_focus_admitted, &inputs);
        let noted = if focus.active {
            self.focus_noted(target)
        } else {
            Noted::default()
        };
        let due = releases.and_then(|r| r.due);
        (release::first_in_queue(&inputs, next), focus, noted, due)
    }

    /// The issues whose working copy a lease still holds (a run that has not ended yet, such as a
    /// resolver run that reported its outcome): a claim would be refused, so they wait (#1493).
    fn held_leases(&self, config: &Config) -> BTreeSet<String> {
        self.state_dir
            .as_deref()
            .and_then(|dir| {
                dispatch::lease::LeaseStore::load(&dispatch::lease::file_path(dir)).ok()
            })
            .map(|store| {
                store.held(
                    OffsetDateTime::now_utc().unix_timestamp(),
                    config.dispatch.lease_grace_seconds,
                )
            })
            .unwrap_or_default()
    }

    /// The running issues of `target` (`in-progress` or `in-review`: their branch has not landed)
    /// with the files their branch changes, for the overlap wait (#1576): what the dispatcher
    /// last read from the working copy here or, for a run on a worker machine, from the forge,
    /// and the paths the issue names. `None` where the wait does not apply: switched off for the
    /// repo, or a writer without a state folder (the wait could not stay bounded).
    fn overlap_running(
        &self,
        target: &Target,
        config: &Config,
        items: &[crate::forge::maintenance::ManagedIssue],
    ) -> Option<Vec<dispatch::overlap::Running>> {
        let dir = self.state_dir.as_deref()?;
        if !config.rule_on(
            &target.config.account_id,
            &target.repo.full_name,
            config::Rule::OverlapWait,
        ) {
            return None;
        }
        let branches = dispatch::overlap::BranchFiles::load(dir);
        Some(
            items
                .iter()
                .filter(|item| item.issue.open && item.issue.kind == IssueKind::Issue)
                .filter(|item| {
                    let labels = config.profile.labels(&item.issue.labels);
                    labels.contains(catalog::IN_PROGRESS) || labels.contains(catalog::IN_REVIEW)
                })
                .map(|item| {
                    let mut files = dispatch::overlap::expected_files(&item.issue.body);
                    if let Some(record) =
                        branches.branches.get(&lease_key(target, item.issue.number))
                    {
                        files.extend(record.files.iter().cloned());
                    }
                    dispatch::overlap::Running {
                        number: item.issue.number,
                        files,
                    }
                })
                .collect(),
        )
    }

    /// Whether `issue` waits this round because a running branch of its repo changes the files
    /// it names or its earlier branch changed (#1576); records when it began waiting under the
    /// wait file's lock, so the wait stays bounded across rounds and restarts, and logs
    /// `dispatch.overlap_wait` once per wait. A wait file that cannot be written lets it start.
    fn overlap_waits(
        &self,
        target: &Target,
        issue: &Issue,
        running: &[dispatch::overlap::Running],
    ) -> bool {
        use dispatch::overlap::{BranchFiles, Waits};
        let Some(dir) = self.state_dir.as_deref() else {
            return false;
        };
        let key = lease_key(target, issue.number);
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let mut expected = dispatch::overlap::expected_files(&issue.body);
        expected.extend(BranchFiles::load(dir).files_of(&key));
        Waits::update(dir, now, |waits| {
            overlap_decide(waits, &key, issue.number, &expected, running, now)
        })
        .unwrap_or_else(|err| {
            tracing::warn!(event = "dispatch.overlap_wait_error", error = %err, "overlap waits not saved");
            false
        })
    }

    /// Like [`Writer::next_on`], but also skips issues that need a command `host` lacks (their
    /// `tool:` labels, `machine_tools`).
    pub async fn next_lacking(
        &self,
        targets: &[Target],
        config: &Config,
        (worker, host): (&str, &str),
        os: Option<&str>,
        lacks: &[String],
    ) -> Result<Option<Assignment>, Error> {
        // The candidates are chosen without the gate (#2316): a slow forge never stops another
        // writer. The one taken is read again under its repository's gate before the claim.
        if !valid_identifier(worker) || !valid_identifier(host) {
            return Err(Error::InvalidWorker);
        }
        if self.paused(config) {
            return Ok(None);
        }
        let held = self.held_leases(config);
        let fits = Fit::new(config, host, os, lacks);
        let mut candidates = Vec::new();
        // The running branches per target, for the overlap wait (#1576).
        let mut running = std::collections::BTreeMap::new();
        // One repo that cannot be read never stops the others (docs/robustness.md).
        let mut isolation = crate::isolation::RepoIsolation::new("orchestrator.repo_error");
        for (index, target) in targets.iter().enumerate() {
            if !target.config.state.dispatches() {
                continue;
            }
            let read = target.adapter.managed_issues(&target.repo).await;
            let Some(items) = isolation.check(&target.repo.full_name, read) else {
                continue;
            };
            // A split issue waits for its open parts (#1012); only parts Gitoodo's account wrote
            // count, so its login is asked only when a part is open.
            let parts = if split::any_part(items.iter().map(|i| &i.issue)) {
                match target.adapter.current_user().await {
                    Ok(me) => {
                        let earlier = split::earlier_writers(config);
                        split::open_parts(items.iter().map(|i| &i.issue), &|login| {
                            split::is_ours(login, &me.login, &earlier)
                        })
                    }
                    Err(err) => {
                        isolation.check::<()>(&target.repo.full_name, Err(err));
                        continue;
                    }
                }
            } else {
                std::collections::BTreeMap::new()
            };
            // A part that waits for its parent does not hold the parent back (#2109).
            let parts = self.without_cycle_parts(target, parts);
            let (first, focus, noted, due) =
                self.release_order(target, &items, &parts, config).await;
            let strict = |number: u64| focus.admits_noted(number, &noted.focus);
            // Let in only while the focus overflows (the person's option): after the focus.
            let overflow = |number: u64| {
                !strict(number)
                    && noted.overflow.contains(&number)
                    && !focus.other_release.contains(&number)
            };
            let in_focus = |number: u64| strict(number) || overflow(number);
            let weights = config.score_for(&target.config.account_id, &target.repo.full_name);
            let now = OffsetDateTime::now_utc();
            // Days until the next release is due, for its bonus (#1850).
            let due_in = due.and_then(|d| release::due_in_days(&d, release::local_today(now)));
            if let Some(branches) = self.overlap_running(target, config, &items) {
                running.insert(index, branches);
            }
            for item in items {
                let labels = config.profile.labels(&item.issue.labels);
                if !fits.admits(&item.issue)
                    || !in_focus(item.issue.number)
                    || held.contains(&lease_key(target, item.issue.number))
                {
                    continue;
                }
                let score = read_model::score(
                    weights,
                    &item.issue.labels,
                    &labels,
                    (now - item.created_at).whole_hours(),
                    first.contains(&item.issue.number).then_some(due_in),
                );
                let waits_for = parts.get(&item.issue.number).cloned().unwrap_or_default();
                candidates.push((
                    overflow(item.issue.number),
                    std::cmp::Reverse(read_model::goes_first(
                        first.contains(&item.issue.number),
                        read_model::boosted(weights, &item.issue.labels),
                    )),
                    std::cmp::Reverse(score),
                    item.created_at,
                    item.issue.number,
                    index,
                    item.issue,
                    waits_for,
                ));
            }
        }
        isolation.finish(())?;
        // The first group (the next release and boosted issues), then highest score; ties by
        // creation time, then number. An
        // issue of the next release whose dependencies are open is skipped below, so the rest of
        // the release and then the other issues still go.
        // Issues in no release a held focus lets in (the person's option) go after every
        // issue in focus, so one of the release that can start again always goes first.
        candidates.sort_by_key(|a| (a.0, a.1, a.2, a.3, a.4, a.5));
        for (_, _, _, _, _, index, issue, waits_for) in candidates {
            let target = &targets[index];
            // An issue whose dependencies cannot be read waits; the next one may go.
            match open_dependencies(target, &issue, &waits_for).await {
                Ok(open) if open.is_empty() => {}
                Ok(open) => {
                    let key = lease_key(target, issue.number);
                    let _ = dependencies::note_skip(&key, "dependencies_open", &open);
                    continue;
                }
                Err(err) => {
                    tracing::warn!(event = "orchestrator.issue_error", repo = %target.repo.full_name, issue = issue.number, error = %err, "issue skipped this round");
                    continue;
                }
            }
            if running
                .get(&index)
                .is_some_and(|r| self.overlap_waits(target, &issue, r))
            {
                continue;
            }
            // Checked again under the gate, which another claim, `done`, `flag` or reconcile of
            // this repository holds while it writes: what was read above may be out of date.
            if let Some(claimed) = self
                .claim_checked(target, config, issue.number, (worker, host), &fits)
                .await
            {
                return claimed;
            }
        }
        Ok(None)
    }

    /// Claims issue `number` of `target` under its gate, after reading it again: it must still
    /// `fit` this worker and no lease of this install may hold it (#2316). `None` when it no
    /// longer may: the next candidate goes.
    async fn claim_checked(
        &self,
        target: &Target,
        config: &Config,
        number: u64,
        (worker, host): (&str, &str),
        fits: &Fit<'_>,
    ) -> Option<Result<Option<Assignment>, Error>> {
        let _guard = self.gate.issue(&repo_key(target), number).await;
        if self.paused(config) {
            return Some(Ok(None));
        }
        if self
            .held_leases(config)
            .contains(&lease_key(target, number))
        {
            return None;
        }
        // When the issue was read as ready: the claim race window starts here.
        let read_at = std::time::Instant::now();
        let fresh = match target
            .adapter
            .get_issue(&target.repo, number, IssueKind::Issue)
            .await
        {
            Ok(fresh) => fresh,
            Err(err) => {
                tracing::warn!(event = "orchestrator.issue_error", repo = %target.repo.full_name, issue = number, error = %err, "issue skipped this round");
                return None;
            }
        };
        if !fits.admits(&fresh) {
            tracing::info!(
                event = "orchestration.claim_overtaken",
                repo = %target.repo.full_name,
                issue = number,
                "the issue changed since it was chosen; the next one goes"
            );
            return None;
        }
        Some(
            self.claim(target, config, fresh, worker, host, read_at)
                .await,
        )
    }

    /// Claims `issue` across installs (release-gate review M10): status label as a fence, our
    /// login added to the assignees (others stay), lease comment, then a fresh read of the
    /// comments to confirm ours is the oldest active lease of this race. Another dispatcher that
    /// was first wins; then our lease is withdrawn and only our own assignee is taken back, so
    /// the winner's labels and assignees stay untouched. `Ok(None)` when the race was lost.
    async fn claim(
        &self,
        target: &Target,
        config: &Config,
        mut issue: Issue,
        worker: &str,
        host: &str,
        read_at: std::time::Instant,
    ) -> Result<Option<Assignment>, Error> {
        let now = OffsetDateTime::now_utc();
        let lease = Lease {
            id: format!(
                "{}-{}-{}-{}",
                issue.number,
                now.unix_timestamp_nanos(),
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ),
            worker: worker.into(),
            host: host.into(),
            work: WorkKey::new(
                target.config.account_id.clone(),
                target.repo.full_name.clone(),
                WorkItem::new(issue.kind, issue.number),
            ),
            expires_at: now + time::Duration::seconds(i64::from(config.lease_seconds)),
            completed: false,
            withdrawn: false,
            // Also for a worker on a satellite: the lease is this install's, wherever it runs.
            origin: config.local_host.name.clone(),
        };
        // Add the reservation BEFORE removing ready. On an ambiguous/partial failure, the
        // in-progress label fences future next calls, even if no audit comment was committed.
        set_status(target, config, &issue, catalog::IN_PROGRESS).await?;
        let actor = target.adapter.current_user().await?.login;
        let was_assigned = issue
            .assignees
            .iter()
            .any(|a| a.eq_ignore_ascii_case(&actor));
        // Added, never replaced: a person or another install already assigned stays (M10).
        target
            .adapter
            .add_assignee(&target.repo, issue.number, IssueKind::Issue, &actor)
            .await?;
        let locale = config.forge_locale(
            &target.config.account_id,
            &target.repo.full_name,
            &issue.title,
        );
        let own = post_audit_in(target, &lease, locale, "").await?;
        // Compare and confirm: a fresh read decides whether another dispatcher was first.
        let comments = target
            .adapter
            .list_comments(&target.repo, issue.number, IssueKind::Issue)
            .await?;
        let leases = trusted_leases(
            &comments,
            &actor,
            &target.writers,
            &target.repo.full_name,
            lease.work.item,
        );
        let window =
            time::Duration::try_from(read_at.elapsed() + CLAIM_SKEW).unwrap_or(time::Duration::MAX);
        if let Race::Lost { winner } =
            decide_race(&leases, &own, &lease, window, OffsetDateTime::now_utc())
        {
            tracing::info!(
                event = "orchestration.claim_lost",
                repo = %target.repo.full_name,
                issue = issue.number,
                "another dispatcher claimed the issue first; backing off"
            );
            let mut withdrawn = lease;
            withdrawn.withdrawn = true;
            post_audit_in(target, &withdrawn, locale, "").await?;
            // Only our own assignee goes, and only when we added it and the winner is not the
            // same login (two installs on one account share it).
            if !was_assigned && !winner.eq_ignore_ascii_case(&actor) {
                target
                    .adapter
                    .remove_assignee(&target.repo, issue.number, IssueKind::Issue, &actor)
                    .await?;
            }
            return Ok(None);
        }
        // From the second attempt on the line says which one it is (best effort).
        let attempt = attempt_of(&leases, &lease);
        if attempt > 1
            && let Ok(body) = audit_body(&lease, locale, attempt, "")
        {
            let _ = target
                .adapter
                .edit_comment(&target.repo, issue.number, IssueKind::Issue, own.id, &body)
                .await;
        }
        // The worker clarifies first (its brief says so, [`brief::CLARIFY_RULE`]); the label goes
        // now, so an answer to its question leads to the work, not to clarifying again (#1511).
        // The returned issue keeps it for the brief.
        for label in issue
            .labels
            .iter()
            .filter(|l| config.profile.canonical(l) == catalog::NEEDS_CLARIFICATION)
        {
            let _ = target
                .adapter
                .remove_label(&target.repo, issue.number, IssueKind::Issue, label)
                .await;
        }
        issue
            .labels
            .retain(|l| !catalog::is_status(config.profile.canonical(l)));
        issue
            .labels
            .push(config.profile.name(catalog::IN_PROGRESS).into());
        if !was_assigned {
            issue.assignees.push(actor);
        }
        Ok(Some(Assignment { lease, issue }))
    }

    /// Completes the lease `lease_id` of `worker`: finds its issue without the gate (#2316),
    /// then reads the issue and its lease comments again under the issue's gate and writes from
    /// that read only ([`Self::complete`]). A lease another step superseded meanwhile is stale.
    pub async fn done(
        &self,
        targets: &[Target],
        config: &Config,
        worker: &str,
        lease_id: &str,
        result: &str,
    ) -> Result<Lease, Error> {
        let number = lease_id
            .split('-')
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or(Error::StaleLease)?;
        // A repo that cannot be read never hides the lease of another (docs/robustness.md); a
        // lease not found anywhere reports the first read error, if one happened.
        let mut unread: Option<ForgeError> = None;
        for target in targets.iter().filter(|t| t.config.state.writes()) {
            let read = async {
                let actor = target.adapter.current_user().await?.login;
                let items = target.adapter.managed_issues(&target.repo).await?;
                Ok::<_, ForgeError>((actor, items))
            };
            let (actor, items) = match read.await {
                Ok(read) => read,
                Err(err) => {
                    tracing::warn!(event = "orchestrator.repo_error", repo = %target.repo.full_name, error = %err, "repo skipped this round");
                    unread.get_or_insert(err);
                    continue;
                }
            };
            if !items.iter().any(|i| i.issue.number == number) {
                continue;
            }
            let comments = target
                .adapter
                .list_comments(&target.repo, number, IssueKind::Issue)
                .await?;
            let item = WorkItem::Issue(number);
            let leases = trusted_leases(
                &comments,
                &actor,
                &target.writers,
                &target.repo.full_name,
                item,
            );
            if current_lease(leases.iter().map(|(_, l)| l))
                .is_none_or(|l| !lease_of(l, target, lease_id, item))
            {
                continue;
            }
            let _guard = self.gate.issue(&repo_key(target), number).await;
            return self
                .complete(target, config, (&actor, worker), (lease_id, number), result)
                .await;
        }
        Err(unread.map_or(Error::StaleLease, Error::Forge))
    }

    /// The writes of [`Self::done`] on issue `number` of `target`, under its gate: the issue
    /// and its lease comments are read again, so a lease superseded or an issue flagged since
    /// it was found is refused instead of being moved on from an old read.
    async fn complete(
        &self,
        target: &Target,
        config: &Config,
        (actor, worker): (&str, &str),
        (lease_id, number): (&str, u64),
        result: &str,
    ) -> Result<Lease, Error> {
        let issue = target
            .adapter
            .get_issue(&target.repo, number, IssueKind::Issue)
            .await?;
        let comments = target
            .adapter
            .list_comments(&target.repo, number, IssueKind::Issue)
            .await?;
        let item = WorkItem::Issue(number);
        let leases = trusted_leases(
            &comments,
            actor,
            &target.writers,
            &target.repo.full_name,
            item,
        );
        let Some(mut lease) = current_lease(leases.iter().map(|(_, l)| l))
            .filter(|l| lease_of(l, target, lease_id, item))
            .cloned()
        else {
            return Err(Error::StaleLease);
        };
        validate_lease(&lease, worker, OffsetDateTime::now_utc())?;
        if lease.completed {
            return Ok(lease);
        }
        if issue.open {
            let labels = config.profile.labels(&issue.labels);
            if !status_owned(&labels) {
                return Err(Error::StatusChanged);
            }
            // Merged, but the forge keeps the issue open for its dependencies: it waits for
            // them (`blocked`), and the classifier closes it once they are closed.
            let status = if result == blocked::MERGED_WAITING {
                catalog::BLOCKED
            } else {
                catalog::IN_REVIEW
            };
            set_status(target, config, &issue, status).await?;
        } else {
            // The dispatcher closes the issue with the merge before it reports the run done
            // (#848): the work is over, so the lease completes and the closed issue keeps no
            // status label instead of moving to review.
            clear_status(target, config, &issue).await?;
        }
        let assignees: Vec<_> = issue
            .assignees
            .iter()
            .filter(|a| !a.eq_ignore_ascii_case(actor))
            .cloned()
            .collect();
        target
            .adapter
            .set_assignees(&target.repo, number, IssueKind::Issue, &assignees)
            .await?;
        lease.completed = true;
        // The run's comment says it is done (#1493): one comment per attempt, edited, with a
        // new one only where the forge cannot edit.
        let locale = config.forge_locale(
            &target.config.account_id,
            &target.repo.full_name,
            &issue.title,
        );
        let body = audit_body(&lease, locale, attempt_of(&leases, &lease), result)?;
        let claimed = leases
            .iter()
            .rev()
            .find(|(_, l)| l.id == lease.id && !l.completed && !l.withdrawn)
            .map(|(c, _)| c.id);
        let edited = match claimed {
            Some(id) => match target
                .adapter
                .edit_comment(&target.repo, lease.number(), lease.kind(), id, &body)
                .await
            {
                Ok(()) => true,
                Err(err) if crate::forge::once::uncertain(&err) => return Err(err.into()),
                Err(_) => false,
            },
            None => false,
        };
        if !edited {
            target
                .adapter
                .post_comment(&target.repo, lease.number(), lease.kind(), &body)
                .await?;
        }
        Ok(lease)
    }

    /// Sets `needs-human` or `stalled` on `issue` and removes its status label, inside the writer
    /// lock. The only way the dispatcher and `gitoodo ask` change labels (spec 8.3).
    pub async fn flag(
        &self,
        target: &Target,
        config: &Config,
        issue: u64,
        flag: &str,
    ) -> Result<(), Error> {
        crate::forge::host_gate::interactive(async {
            let _guard = self.gate.issue(&repo_key(target), issue).await;
            let items = target.adapter.managed_issues(&target.repo).await?;
            let item = items
                .into_iter()
                .find(|i| i.issue.number == issue)
                .ok_or(Error::StatusChanged)?;
            if flag == catalog::NEEDS_HUMAN {
                self.mark_new_wait(target, &item.issue).await;
            }
            let name = config.profile.name(flag).to_owned();
            // A legacy alias of the flag already on the issue (`an:mensch`) counts as set.
            if !item
                .issue
                .labels
                .iter()
                .any(|l| config.profile.canonical(l) == flag)
            {
                target
                    .adapter
                    .add_labels(
                        &target.repo,
                        issue,
                        IssueKind::Issue,
                        std::slice::from_ref(&name),
                    )
                    .await?;
            }
            // A question on a stuck issue (the resolver's, `docs/orchestrator/resolver.md`) takes it out
            // of the stuck list: `stalled` goes, the question alone says what the issue waits for (the
            // read model reads `needs-human` before `stalled` anyway, #1535). Stalling an `in-review`
            // issue (failed checks after max restarts, branch stuck, missing checks; #2415) drops
            // `in-review` too so `in-review` does not hide `stalled`.
            for label in item.issue.labels.iter().filter(|l| {
                let c = config.profile.canonical(l);
                c == catalog::IN_PROGRESS
                    || (flag == catalog::STALLED && c == catalog::IN_REVIEW)
                    || (flag == catalog::NEEDS_HUMAN && c == catalog::STALLED)
            }) {
                target
                    .adapter
                    .remove_label(&target.repo, issue, IssueKind::Issue, label)
                    .await?;
            }
            Ok(())
        })
        .await
    }

    /// Moves an open issue currently `in-progress` to `in-review` (#2415): read fresh under the
    /// issue gate so a closed issue or one that already moved on is untouched. `true` when changed.
    pub async fn in_review(
        &self,
        target: &Target,
        config: &Config,
        issue: u64,
    ) -> Result<bool, Error> {
        self.transition_status(
            target,
            config,
            issue,
            catalog::IN_PROGRESS,
            catalog::IN_REVIEW,
        )
        .await
    }

    /// Moves an open issue currently `in-review` back to `in-progress` when a restarted worker
    /// starts (#2415): read fresh under the issue gate. `true` when changed.
    pub async fn in_progress(
        &self,
        target: &Target,
        config: &Config,
        issue: u64,
    ) -> Result<bool, Error> {
        self.transition_status(
            target,
            config,
            issue,
            catalog::IN_REVIEW,
            catalog::IN_PROGRESS,
        )
        .await
    }

    async fn transition_status(
        &self,
        target: &Target,
        config: &Config,
        issue: u64,
        from: &str,
        to: &str,
    ) -> Result<bool, Error> {
        crate::forge::host_gate::interactive(async {
            let _guard = self.gate.issue(&repo_key(target), issue).await;
            let read = target
                .adapter
                .get_issue(&target.repo, issue, IssueKind::Issue)
                .await?;
            if !read.open {
                return Ok(false);
            }
            let labels = config.profile.labels(&read.labels);
            if !labels.contains(from) {
                return Ok(false);
            }
            set_status(target, config, &read, to).await?;
            Ok(true)
        })
        .await
    }

    /// A new `needs-human`: what a person wrote before it can no longer end the wait
    /// ([`answer_marks`]), before the label is set. A failed read or write only logs: the answer
    /// that ends a wait raises the mark as well.
    async fn mark_new_wait(&self, target: &Target, issue: &Issue) {
        let key = intake::log_key(target, issue.number);
        let marked = match target
            .adapter
            .list_comments(&target.repo, issue.number, IssueKind::Issue)
            .await
        {
            Ok(comments) => answer_marks::raised_at(&comments).map_or(Ok(()), |id| {
                answer_marks::raise(self.state_dir.as_deref(), &key, id)
            }),
            Err(err) => Err(err.to_string()),
        };
        if let Err(error) = marked {
            tracing::warn!(event = "question.mark_failed", component = "question", issue = %key, error = %error, "older answers may end the new wait");
        }
    }

    /// Removes the in-progress label of `issue` without flagging it, so the issue returns to the
    /// queue (used when automation is paused or a repo is switched off). Allowed while paused.
    pub async fn release(&self, target: &Target, config: &Config, issue: u64) -> Result<(), Error> {
        crate::forge::host_gate::interactive(async {
            let _guard = self.gate.issue(&repo_key(target), issue).await;
            let items = target.adapter.managed_issues(&target.repo).await?;
            let Some(item) = items.into_iter().find(|i| i.issue.number == issue) else {
                return Ok(());
            };
            for label in item
                .issue
                .labels
                .iter()
                .filter(|l| config.profile.canonical(l) == catalog::IN_PROGRESS)
            {
                target
                    .adapter
                    .remove_label(&target.repo, issue, IssueKind::Issue, label)
                    .await?;
            }
            Ok(())
        })
        .await
    }

    /// Puts an orphaned issue back into the queue (#868): read fresh, and only if it is still
    /// open and in progress, `in-progress` goes and `ready` comes. Allowed while paused. `true`
    /// when the labels changed.
    pub async fn requeue(
        &self,
        target: &Target,
        config: &Config,
        issue: u64,
    ) -> Result<bool, Error> {
        crate::forge::host_gate::interactive(async {
            let _guard = self.gate.issue(&repo_key(target), issue).await;
            let outcome = orphans::reset(
                target.adapter.as_ref(),
                &target.repo,
                issue,
                &config.profile,
            )
            .await?;
            Ok(outcome == orphans::Reset::Done)
        })
        .await
    }

    /// Puts an issue that is `stalled` only because of machine faults (#982), or for a cause that
    /// no longer holds, back into the queue with `note`: read fresh, and only if it is still open and stalled, a note goes on it, `stalled` goes
    /// and `ready` comes. Allowed while paused. `true` when the labels changed.
    pub async fn restore(
        &self,
        target: &Target,
        config: &Config,
        issue: u64,
        note: recovery::Note,
    ) -> Result<bool, Error> {
        let _guard = self.gate.issue(&repo_key(target), issue).await;
        let outcome = recovery::restore(
            target.adapter.as_ref(),
            &target.repo,
            issue,
            &config.profile,
            (note, &|text: &str| {
                config
                    .forge_writing
                    .locale(target.config.forge_language, text)
            }),
        )
        .await?;
        Ok(outcome == recovery::Restore::Done)
    }

    /// Puts a stuck issue the resolver got moving back into the queue
    /// (`docs/orchestrator/resolver.md`): read fresh, and only if it is still open and stalled,
    /// `stalled` goes and `ready` comes; the dispatcher posted the note. Allowed while paused.
    /// `true` when the labels changed.
    pub async fn unstall(
        &self,
        target: &Target,
        config: &Config,
        issue: u64,
    ) -> Result<bool, Error> {
        let _guard = self.gate.issue(&repo_key(target), issue).await;
        let read = target
            .adapter
            .get_issue(&target.repo, issue, IssueKind::Issue)
            .await?;
        if !read.open {
            return Ok(false);
        }
        let Some(change) = recovery::restore_change(&read.labels, &config.profile) else {
            return Ok(false);
        };
        if !change.add.is_empty() {
            target
                .adapter
                .add_labels(&target.repo, issue, IssueKind::Issue, &change.add)
                .await?;
        }
        for label in &change.remove {
            target
                .adapter
                .remove_label(&target.repo, issue, IssueKind::Issue, label)
                .await?;
        }
        Ok(true)
    }

    /// Runs the same deterministic rules as label-sync: reads without the writer's gate and
    /// takes it for each step's writes, after checking that no other writer changed what the
    /// step read (`hygiene::Hold`, #2316). Does nothing while all automation is paused.
    pub async fn reconcile(&self, target: &Target, config: &Config) -> Result<Vec<String>, Error> {
        if self.paused(config) {
            return Ok(Vec::new());
        }
        let hold = hygiene::Hold::new(&self.gate, repo_key(target));
        let done = hygiene::reconcile(target, config, self.state_dir.as_deref(), &hold).await?;
        self.note_milestones(target, done.milestones.as_deref());
        Ok(done.notices)
    }
}

/// The key of issue `number` of `target` in the dispatcher's lease file.
/// The overlap rule for candidate `number` under `key` with its `expected` files, kept in
/// `waits` (#1576): `true` while it waits.
fn overlap_decide(
    waits: &mut dispatch::overlap::Waits,
    key: &str,
    number: u64,
    expected: &BTreeSet<String>,
    running: &[dispatch::overlap::Running],
    now: i64,
) -> bool {
    use dispatch::overlap::{MAX_WAIT_SECS, Verdict, Wait, verdict};
    let since = waits.waits.get(key).map(|w| w.since);
    match verdict(number, expected, running, since, now) {
        Verdict::Wait { other, files } => {
            let files: Vec<String> = files.into_iter().collect();
            let logged = files.join(" ");
            let wait = Wait {
                since: since.unwrap_or(now),
                other,
                files,
            };
            if waits.waits.insert(key.to_owned(), wait).is_none() {
                tracing::info!(
                    event = "dispatch.overlap_wait",
                    issue = %key,
                    other = other,
                    files = %logged,
                    max_wait_secs = MAX_WAIT_SECS,
                    "ready issue waits for a running branch with the same files"
                );
            }
            true
        }
        // Started anyway past the bound: the record stays until it ages out, so a lost claim
        // race does not begin a fresh wait.
        Verdict::Start if since.is_some_and(|s| now - s >= MAX_WAIT_SECS) => false,
        Verdict::Start => {
            if let Some(Wait { since, .. }) = waits.waits.remove(key) {
                tracing::info!(
                    event = "dispatch.overlap_wait_end",
                    issue = %key,
                    waited_secs = now - since,
                    "ready issue no longer waits for a running branch"
                );
            }
            false
        }
    }
}

/// The open dependencies of `issue` and its open parts `waits_for` (#1012).
async fn open_dependencies(
    target: &Target,
    issue: &Issue,
    waits_for: &BTreeSet<u64>,
) -> Result<BTreeSet<dependencies::Key>, ForgeError> {
    let comments = target
        .adapter
        .list_comments(&target.repo, issue.number, IssueKind::Issue)
        .await?;
    let refs = dependencies::all(target.adapter.as_ref(), issue, &comments, &target.repo).await?;
    let mut open = dependencies::open_refs(target.adapter.as_ref(), &target.repo, &refs).await?;
    open.extend(
        waits_for
            .iter()
            .map(|n| (target.repo.full_name.clone(), *n)),
    );
    Ok(open)
}

/// Whether a worker on `host` may take an open issue by its labels ([`Writer::next_lacking`]):
/// `ready` and nothing that holds it, its `host:`, `os:` and `tool:` labels fit.
struct Fit<'a> {
    config: &'a Config,
    host: &'a str,
    /// This machine also answers to its name and aliases (#750), and a platform alias names any
    /// host with that system unless it names a machine; the same rule as the dispatcher's host
    /// choice.
    aliases: Vec<String>,
    /// Its system for platform aliases (`host:mac`); this machine's is known without asking.
    host_os: Option<&'a str>,
    os: Option<&'a str>,
    lacks: &'a [String],
}

impl<'a> Fit<'a> {
    fn new(config: &'a Config, host: &'a str, os: Option<&'a str>, lacks: &'a [String]) -> Self {
        Self {
            config,
            host,
            aliases: config.host_aliases(host),
            host_os: os.or((host == dispatch::host::LOCAL_ID).then_some(std::env::consts::OS)),
            os,
            lacks,
        }
    }

    fn admits(&self, issue: &Issue) -> bool {
        let labels = self.config.profile.labels(&issue.labels);
        let host_labels: Vec<_> = labels
            .iter()
            .filter_map(|l| l.strip_prefix("host:"))
            .collect();
        let os_labels: Vec<_> = labels
            .iter()
            .filter_map(|l| l.strip_prefix("os:"))
            .map(dispatch::host::normalize_os)
            .collect();
        issue.open
            && labels.contains(catalog::READY)
            && !labels.iter().any(|l| {
                matches!(l.as_str(), "needs-human" | "stalled" | "extern")
                    || (catalog::is_status(l) && l != catalog::READY)
            })
            && (host_labels.is_empty()
                || host_labels.iter().any(|l| {
                    dispatch::host::label_fits(
                        l,
                        self.host,
                        &self.aliases,
                        self.host_os,
                        self.config.knows_host(l),
                        &self.config.platform_aliases,
                    )
                }))
            && !self.os.is_some_and(|os| {
                !os_labels.is_empty() && !os_labels.contains(&dispatch::host::normalize_os(os))
            })
            && !crate::machine_tools::from_labels(&issue.labels)
                .iter()
                .any(|t| self.lacks.contains(t))
    }
}

/// Whether `lease` is the lease `id` of work item `item` in `target`'s repository and account.
fn lease_of(lease: &Lease, target: &Target, id: &str, item: WorkItem) -> bool {
    lease.id == id
        && lease.work.repo == target.repo.full_name
        && lease.work.item == item
        && lease.work.account == target.config.account_id
}

fn lease_key(target: &Target, number: u64) -> String {
    dispatch::lease::issue_key(&target.config.account_id, &target.repo.full_name, number)
}

fn valid_identifier(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 200 && !value.chars().any(char::is_control)
}

pub fn validate_lease(lease: &Lease, worker: &str, now: OffsetDateTime) -> Result<(), Error> {
    if lease.worker != worker {
        return Err(Error::ForeignLease);
    }
    if lease.expired(now) {
        return Err(Error::ExpiredLease);
    }
    Ok(())
}

fn parse_audit(body: &str) -> Option<Lease> {
    let rest = body.strip_prefix(AUDIT)?;
    let (json, _) = rest.split_once("\n-->")?;
    serde_json::from_str(json).ok()
}

/// The lease comment: the lease for the cores in a hidden part, for people one calm line in the
/// forge's language ([`lease_texts::body`], #1493), the run's `note` folded away.
fn audit_body(
    lease: &Lease,
    locale: crate::forge_language::Locale,
    attempt: usize,
    note: &str,
) -> Result<String, ForgeError> {
    let json = serde_json::to_string(lease)
        .map_err(|_| ForgeError::Decode("cannot encode lease".into()))?;
    let stage = if lease.withdrawn {
        lease_texts::Stage::Withdrawn
    } else if lease.completed {
        lease_texts::Stage::Done
    } else {
        lease_texts::Stage::Working
    };
    Ok(format!(
        "{AUDIT}{json}\n-->\n{}",
        lease_texts::body(locale, stage, attempt, &lease.host, note)
    ))
}

#[cfg(test)]
async fn post_audit(
    target: &Target,
    lease: &Lease,
    result: &str,
) -> Result<crate::model::Comment, ForgeError> {
    post_audit_in(target, lease, crate::forge_language::Locale::En, result).await
}

async fn post_audit_in(
    target: &Target,
    lease: &Lease,
    locale: crate::forge_language::Locale,
    note: &str,
) -> Result<crate::model::Comment, ForgeError> {
    let body = audit_body(lease, locale, 1, note)?;
    target
        .adapter
        .post_comment(&target.repo, lease.number(), lease.kind(), &body)
        .await
}

/// The attempt `lease` is on its issue: its place among the leases not taken back.
fn attempt_of(leases: &[(&crate::model::Comment, Lease)], lease: &Lease) -> usize {
    let withdrawn: std::collections::HashSet<&str> = leases
        .iter()
        .filter(|(_, l)| l.withdrawn)
        .map(|(_, l)| l.id.as_str())
        .collect();
    let mut ids: Vec<&str> = Vec::new();
    for (_, l) in leases {
        if !withdrawn.contains(l.id.as_str()) && !ids.contains(&l.id.as_str()) {
            ids.push(&l.id);
        }
    }
    ids.iter()
        .position(|id| *id == lease.id)
        .map_or(1, |p| p + 1)
}

/// Removes the statuses the orchestrator owns (`in-progress`, `in-review`) from `issue`: a closed
/// issue has no run left. Statuses a human set stay.
async fn clear_status(target: &Target, config: &Config, issue: &Issue) -> Result<(), ForgeError> {
    for label in issue.labels.iter().filter(|l| {
        let canonical = config.profile.canonical(l);
        canonical == catalog::IN_PROGRESS || canonical == catalog::IN_REVIEW
    }) {
        target
            .adapter
            .remove_label(&target.repo, issue.number, IssueKind::Issue, label)
            .await?;
    }
    Ok(())
}

async fn set_status(
    target: &Target,
    config: &Config,
    issue: &Issue,
    status: &str,
) -> Result<(), ForgeError> {
    let profile = &config.profile;
    // Reuse the name the issue already carries (legacy or renamed) instead of relabelling.
    let actual = issue
        .labels
        .iter()
        .find(|l| profile.canonical(l) == status)
        .map_or_else(|| profile.name(status).to_owned(), Clone::clone);
    if !issue.labels.contains(&actual) {
        target
            .adapter
            .add_labels(
                &target.repo,
                issue.number,
                IssueKind::Issue,
                std::slice::from_ref(&actual),
            )
            .await?;
    }
    for label in issue
        .labels
        .iter()
        .filter(|l| catalog::is_status(config.profile.canonical(l)) && *l != &actual)
    {
        target
            .adapter
            .remove_label(&target.repo, issue.number, IssueKind::Issue, label)
            .await?;
    }
    Ok(())
}
