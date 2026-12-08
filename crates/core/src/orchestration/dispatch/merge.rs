//! Merge step (spec 7.8): enable the forge's auto-merge where the forge itself requires checks,
//! otherwise merge once CI is green on the head commit, pinned to that commit; then close the
//! issue explicitly (a merge into `dev` does not close `Closes #n` issues on every forge).
//!
//! Without checks the forge requires, every check the head reported gates the merge, and a head
//! that reports none merges only after [`DEFAULT_CI_GRACE`] (configurable), so CI that has not
//! started yet is not taken for "no CI". A check the forge requires that never reports for the
//! head while nothing else runs ends the wait after [`CHECKS_MISSING_AFTER`] (#2064).

use crate::alerts::MergeCause;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{ChecksState, IssueKind, MergeMethod, MergeOptions, PullState, Repo};
use crate::orchestration::{close_texts, note_texts};
use crate::work_key::WorkItem;
use std::time::{Duration, Instant};

/// How long a head without any reported check waits for CI to show up before it counts as a
/// repo without CI (`dispatch.ci_grace_seconds`).
pub const DEFAULT_CI_GRACE: Duration = Duration::from_secs(180);

/// How long a head may go without any status for a check the forge requires, while no reported
/// check is pending, before the merge step stops waiting for it (#2064). CI that runs at all
/// reports its statuses as queued or running as soon as its run exists, within a minute or two of
/// the push, and a busy runner keeps them pending rather than absent; a required check that has
/// no status at all after half an hour belongs to a run that skipped it (a workflow whose `if:`
/// was false) or never started, and waiting longer brings nothing. Half an hour is also the
/// longest merge retry delay ([`RETRY_MAX`]), so a slow forge or webhook gets at least one full
/// retry. A longer configured CI grace period raises it ([`checks_missing_after`]).
pub const CHECKS_MISSING_AFTER: Duration = Duration::from_secs(30 * 60);

/// The limit of [`CHECKS_MISSING_AFTER`] for a CI grace period of `ci_grace`: never shorter than
/// the time a head may wait for its first check at all.
#[must_use]
pub fn checks_missing_after(ci_grace: Duration) -> Duration {
    CHECKS_MISSING_AFTER.max(ci_grace)
}

fn missing_checks_due(age: Duration, ci_grace: Duration) -> bool {
    age >= checks_missing_after(ci_grace)
}

/// What one merge attempt did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    /// The forge will merge by itself; the issue is closed once the merge is seen.
    AutoMergeEnabled { method: MergeMethod },
    /// Merged now (pinned to `sha`) and the issue is closed.
    Merged { method: MergeMethod, sha: String },
    /// Merged now (pinned to `sha`), but the forge refuses to close the issue while issues it
    /// depends on by the forge's own dependency feature are open (Forgejo and Gitea answer 412).
    /// The work is in; the issue waits for those issues and is closed once they are
    /// ([`is_dependency_refusal`]).
    MergedWaiting { method: MergeMethod, sha: String },
    /// Checks are still running or not reported: try again later.
    Waiting,
    /// A check the forge requires never reported anything for the current head, no reported
    /// check is pending, and the head is older than [`checks_missing_after`] (#2064): CI skipped
    /// or never ran it, so waiting on brings nothing. `names` are the missing checks as the rule
    /// names them; `behind` says the branch lacks commits of its base, so an update (a new push
    /// that starts CI again) comes first. Nothing was written.
    ChecksMissing { names: Vec<String>, behind: bool },
    /// A check failed: the worker must fix it.
    ChecksFailed,
    /// The branch lacks commits of the base branch and the style needs them (fast-forward-only,
    /// rebase) or the forge refused the merge for it: it must be updated per [`update_kind`] and
    /// pushed before it can merge (#383).
    Behind { method: MergeMethod },
    /// The pull request changes no file against its base (#1880): there is nothing to merge, and
    /// a squash of an empty diff fails on Forgejo with a server error. The caller closes it and
    /// the issue instead ([`close_empty`]); nothing was written.
    Empty,
    /// Checks, reviews and rules passed and the branch is mergeable, but [`Style::prepare_only`]
    /// is set (e.g. a handed-over person's pull request with `MergeBy::Person`): Gitoodo did not
    /// merge it.
    Ready,
}

/// How a branch that is behind its base is brought up to date (#383).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateKind {
    /// Replay the branch onto the base: the history stays linear (fast-forward-only, rebase).
    Rebase,
    /// Merge the base into the branch (squash, merge commit).
    MergeBase,
}

/// The update the merge style needs.
#[must_use]
pub const fn update_kind(method: MergeMethod) -> UpdateKind {
    match method {
        MergeMethod::FastForward | MergeMethod::Rebase => UpdateKind::Rebase,
        MergeMethod::Squash | MergeMethod::Merge => UpdateKind::MergeBase,
    }
}

/// The styles that cannot merge a branch which is behind: they need a linear history.
const fn needs_current_base(method: MergeMethod) -> bool {
    matches!(update_kind(method), UpdateKind::Rebase)
}

/// The merge style in effect for one repo and why (#383).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    pub method: MergeMethod,
    /// The forge offers its own auto-merge.
    pub auto_merge: bool,
    /// For the run log, e.g. `squash (repo setting)`.
    pub reason: String,
    /// Checks the repo requires on top of the forge's (#569); with any, the forge's own
    /// auto-merge is not used because it would not wait for them.
    pub extra_checks: Vec<String>,
    /// The forge needs the branch on top of the base for every method and rebases it itself
    /// (GitLab fast-forward and semi-linear projects, [`MergeOptions::linear`]).
    pub linear: bool,
    /// Wait for checks to appear on a new head before it counts as "no CI".
    pub ci_grace: Duration,
    /// The house rules want the base in the branch before every merge (#2137,
    /// [`crate::pr_care::BaseUpdate::Always`]): a branch behind its base is [`MergeOutcome::Behind`]
    /// whatever the method.
    pub update_always: bool,
    /// Checks Gitoodo sets itself (its pull request review, #2134): they gate only where the
    /// forge's branch protection requires them; the dispatcher decides on them itself.
    pub own_checks: Vec<String>,
    /// The head Gitoodo's review passed on when it must pass (#2134): any other head waits, and
    /// the forge's own auto-merge is not used (it would merge a later push unreviewed).
    pub reviewed_head: Option<String>,
    /// The head the repository's approval policy approved when enforcing (#2135): any other head
    /// waits, and the forge's own auto-merge is not used (it would merge a later push unapproved).
    pub approved_head: Option<String>,
    /// Run every check, review and conflict gate without merging or enabling forge auto-merge
    /// (#2377: handed-over person's pull request with `MergeBy::Person`). Returns
    /// [`MergeOutcome::Ready`] once everything is green and mergeable.
    pub prepare_only: bool,
}

/// Wording of a merge style for the run log.
#[must_use]
pub fn describe_style(configured: MergeMethod, from_repo: bool, chosen: MergeMethod) -> String {
    let source = if from_repo {
        "repo setting"
    } else {
        "dispatcher default"
    };
    if configured == chosen {
        format!("{chosen} ({source})")
    } else {
        format!("{chosen} ({source} {configured} is not allowed by the forge)")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    #[error("the repo allows none of the merge methods Gitoodo can run")]
    NoMethod,
    #[error(transparent)]
    Forge(#[from] ForgeError),
}

/// Fallback order when the configured method is not allowed: squash stays the preferred style.
const FALLBACK: [MergeMethod; 4] = [
    MergeMethod::Squash,
    MergeMethod::FastForward,
    MergeMethod::Merge,
    MergeMethod::Rebase,
];

/// Configured method when the repo allows it, otherwise the first allowed one in the order
/// squash, fast-forward-only, merge, rebase (so a repo that only offers fast-forward-only still
/// merges), `None` without any.
#[must_use]
pub fn choose_method(configured: MergeMethod, options: &MergeOptions) -> Option<MergeMethod> {
    if options.methods.contains(&configured) {
        Some(configured)
    } else {
        FALLBACK.into_iter().find(|m| options.methods.contains(m))
    }
}

/// Everything the merge decision depends on, read from the forge beforehand.
#[derive(Debug, Clone, Copy)]
pub struct MergeFacts {
    /// The method [`choose_method`] picked.
    pub method: MergeMethod,
    /// The forge needs the base in the branch whatever the method ([`Style::linear`]).
    pub linear: bool,
    /// The forge offers its own auto-merge and it was not refused for this pull yet.
    pub try_auto_merge: bool,
    /// The head contains the base branch head; only read for styles that need it.
    pub up_to_date: bool,
    /// Worst state of the gating checks: the forge's required ones when it names any, else every
    /// check the head reported (plus the repo's extra checks either way).
    pub checks: ChecksState,
    /// The forge revealed its rules and they require at least one check: its auto-merge then
    /// waits for CI by itself. Without that it would merge at once, red CI or not.
    pub forge_requires_checks: bool,
    /// The head has been known for at least the CI grace period.
    pub grace_over: bool,
}

/// The next step of the merge gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeDecision {
    Behind,
    AutoMerge,
    Wait,
    ChecksFailed,
    /// Merge now, pinned to the checked head commit (`head_commit_id` on Forgejo).
    MergeNow,
}

/// Pure merge decision. Fast-forward-only and rebase (and every method of a linear GitLab
/// project) need a head on top of the base, so a stale branch is `Behind` before anything else
/// (squash and merge commit take it as it is; the forge's refusal makes them `Behind` later). A
/// failed gating check fails the gate. The forge's auto-merge is used only where the forge itself
/// requires checks; otherwise a pending check waits and a head without any check merges only
/// after the grace period (CI may not have started yet). A required check nobody reported counts
/// as pending.
#[must_use]
pub const fn decide(facts: MergeFacts) -> MergeDecision {
    if (needs_current_base(facts.method) || facts.linear) && !facts.up_to_date {
        return MergeDecision::Behind;
    }
    if matches!(facts.checks, ChecksState::Failure) {
        return MergeDecision::ChecksFailed;
    }
    if facts.try_auto_merge && facts.forge_requires_checks {
        return MergeDecision::AutoMerge;
    }
    match facts.checks {
        ChecksState::Success => MergeDecision::MergeNow,
        ChecksState::Failure => MergeDecision::ChecksFailed,
        ChecksState::Pending => MergeDecision::Wait,
        ChecksState::None if facts.grace_over => MergeDecision::MergeNow,
        ChecksState::None => MergeDecision::Wait,
    }
}

/// When the merge gate first saw the pull's current head: the CI grace period runs from there.
/// A new head (push, update) starts it again.
#[derive(Debug, Clone, Default)]
pub struct HeadClock {
    head: Option<(String, Instant)>,
    auto_merge_refused: Vec<MergeMethod>,
}

impl HeadClock {
    /// A clock that saw `sha` first at `at` (tests, restored state).
    #[must_use]
    pub fn seen(sha: &str, at: Instant) -> Self {
        Self {
            head: Some((sha.to_owned(), at)),
            auto_merge_refused: Vec::new(),
        }
    }

    fn refuse_auto_merge(&mut self, method: MergeMethod) {
        if !self.auto_merge_refused.contains(&method) {
            self.auto_merge_refused.push(method);
        }
    }

    fn auto_merge_refused(&self, method: MergeMethod) -> bool {
        self.auto_merge_refused.contains(&method)
    }

    /// How long `sha` has been the head; a new head starts at zero.
    pub fn age(&mut self, sha: &str, now: Instant) -> Duration {
        match &self.head {
            Some((known, since)) if known == sha => now.saturating_duration_since(*since),
            _ => {
                self.head = Some((sha.to_owned(), now));
                Duration::ZERO
            }
        }
    }
}

/// Words of a forge that is still busy with the pull request (checking it, or finishing an
/// earlier merge call) rather than refusing it (#1880): Forgejo and Gitea answer such a merge with
/// `405 Please try again later`.
const BUSY: [&str; 6] = [
    "try again later",
    "please try again",
    "try again in a",
    "is being merged",
    "merge is in progress",
    "is still being checked",
];

/// Whether the forge refused a merge only because it is busy with the pull request (#1880): a
/// transient answer, retried with back-off and never read as a branch protection refusal.
#[must_use]
pub fn is_busy(err: &ForgeError) -> bool {
    match err {
        ForgeError::Rejected { status, message } if matches!(*status, 405 | 409 | 423) => {
            let text = message.to_lowercase();
            BUSY.iter().any(|w| text.contains(w))
        }
        _ => false,
    }
}

fn options_refused(err: &ForgeError) -> bool {
    matches!(err, ForgeError::Rejected { status: 405, .. }) && !is_busy(err)
}

/// How the dispatcher treats a failed merge call (#1880).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// The forge is busy with the pull request ([`is_busy`]): try again after the back-off,
    /// nobody is told.
    Busy,
    /// The forge answered with a server error (5xx): try again after the back-off; only a run of
    /// them makes a card, with the forge's own message.
    ServerError,
    /// Anything else, by its [`failure_cause`].
    Other(MergeCause),
}

/// Merge calls in a row answered with a server error before the card says so (#1880): one or
/// two pass on their own (and are retried with back-off), a run of them needs a look.
pub const SERVER_CARD_AFTER: u32 = 3;

/// What the dispatcher does after a merge call ([`MergeRetry::failed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    /// Try again after the back-off; nobody is told (a busy forge, a server error or two).
    Retry,
    /// Try again after the back-off, and show the server-error card (notified once).
    ServerCard,
    /// The branch protection refused: read the rule, which says what to do.
    Refused,
    /// Try again after the back-off; alert the cause (once per cause, then quieter).
    Alert(MergeCause),
    /// Try again after the back-off; the cause was alerted recently.
    Quiet(MergeCause),
}

/// The retry state of one pull request's merge (#1880): the back-off and the run of server
/// errors.
#[derive(Debug, Default)]
pub struct MergeRetry {
    pub backoff: MergeBackoff,
    /// Merge calls in a row the forge answered with a server error.
    pub server_errors: u32,
}

impl MergeRetry {
    /// Records the failed merge call `err`; says what to do.
    pub fn failed(&mut self, err: &MergeError, now: Instant) -> AfterFailure {
        match failure_kind(err) {
            FailureKind::Busy => {
                self.backoff.wait(now);
                AfterFailure::Retry
            }
            FailureKind::ServerError => {
                self.backoff.wait(now);
                self.server_errors = self.server_errors.saturating_add(1);
                if self.server_errors >= SERVER_CARD_AFTER {
                    AfterFailure::ServerCard
                } else {
                    AfterFailure::Retry
                }
            }
            FailureKind::Other(cause) => {
                self.server_errors = 0;
                let alert = self.backoff.failed(cause, now);
                if cause == MergeCause::Protection {
                    AfterFailure::Refused
                } else if alert {
                    AfterFailure::Alert(cause)
                } else {
                    AfterFailure::Quiet(cause)
                }
            }
        }
    }

    /// The merge call went through (whatever its outcome). `true` when a server-error card is to
    /// go: the run of server errors had reached it.
    pub fn answered(&mut self) -> bool {
        self.backoff.recovered();
        std::mem::take(&mut self.server_errors) >= SERVER_CARD_AFTER
    }

    /// Whether the next merge attempt is due.
    #[must_use]
    pub fn due(&self, now: Instant) -> bool {
        self.backoff.due(now)
    }
}

/// The [`FailureKind`] of a failed merge call.
#[must_use]
pub fn failure_kind(err: &MergeError) -> FailureKind {
    match err {
        MergeError::Forge(err) if is_busy(err) => FailureKind::Busy,
        MergeError::Forge(ForgeError::Server { .. }) => FailureKind::ServerError,
        err => FailureKind::Other(failure_cause(err)),
    }
}

/// Category of a failed merge attempt for the user: auth, branch protection, conflict or
/// behind, 406, server; never the forge's raw text. A busy forge ([`is_busy`]) is `Server`, never
/// `Protection`, though Forgejo answers it with 405 (#1880).
#[must_use]
pub fn failure_cause(err: &MergeError) -> MergeCause {
    let MergeError::Forge(err) = err else {
        return MergeCause::Other;
    };
    if is_busy(err) {
        return MergeCause::Server;
    }
    match err {
        ForgeError::Unauthorized | ForgeError::Forbidden { .. } => MergeCause::Auth,
        ForgeError::Rejected { status: 406, .. } => MergeCause::NotAcceptable,
        ForgeError::Rejected { status, message } => {
            let text = message.to_lowercase();
            let any = |words: &[&str]| words.iter().any(|w| text.contains(w));
            if *status == 409
                || any(&[
                    "conflict",
                    "up to date",
                    "up-to-date",
                    "behind",
                    "rebase",
                    "fast-forward",
                    "head branch was modified",
                ])
            {
                MergeCause::Conflict
            } else if *status == 405
                || any(&["protect", "required", "review", "approv", "status check"])
            {
                MergeCause::Protection
            } else {
                MergeCause::Other
            }
        }
        ForgeError::Server { .. }
        | ForgeError::RateLimited { .. }
        | ForgeError::Unreachable
        | ForgeError::Tls => MergeCause::Server,
        ForgeError::NotFound
        | ForgeError::Decode(_)
        | ForgeError::InvalidBaseUrl
        | ForgeError::Redirected => MergeCause::Other,
    }
}

/// Back-off and alert dedupe for a pull whose merge call keeps failing. The next attempt
/// waits twice as long after each failure in a row (1 min up to 30 min); the same cause is
/// alerted once and then again only after a growing quiet time (1 h up to a day), a new cause at
/// once.
#[derive(Debug, Clone, Default)]
pub struct MergeBackoff {
    failures: u32,
    next_try: Option<Instant>,
    alerted: Option<(MergeCause, Instant, Duration)>,
}

/// First retry delay after a failed merge call.
pub const RETRY_FIRST: Duration = Duration::from_secs(60);
/// Longest retry delay.
pub const RETRY_MAX: Duration = Duration::from_secs(30 * 60);
/// Quiet time before the same cause is alerted again, doubled each time.
pub const REALERT_FIRST: Duration = Duration::from_secs(60 * 60);
/// Longest quiet time.
pub const REALERT_MAX: Duration = Duration::from_secs(24 * 60 * 60);

impl MergeBackoff {
    /// Whether the next merge attempt is due.
    #[must_use]
    pub fn due(&self, now: Instant) -> bool {
        self.next_try.is_none_or(|at| now >= at)
    }

    /// Records a failed attempt; `true` when it is to be alerted.
    pub fn failed(&mut self, cause: MergeCause, now: Instant) -> bool {
        self.failures = self.failures.saturating_add(1);
        let factor = 1u32 << self.failures.saturating_sub(1).min(16);
        self.next_try = Some(now + RETRY_FIRST.saturating_mul(factor).min(RETRY_MAX));
        match self.alerted {
            Some((known, at, quiet)) if known == cause => {
                if now.saturating_duration_since(at) < quiet {
                    return false;
                }
                self.alerted = Some((cause, now, quiet.saturating_mul(2).min(REALERT_MAX)));
            }
            _ => self.alerted = Some((cause, now, REALERT_FIRST)),
        }
        true
    }

    /// A transient failure (#1880: a busy forge, a server error): the next attempt waits out the
    /// growing delay like [`Self::failed`], but nothing is alerted.
    pub fn wait(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        let factor = 1u32 << self.failures.saturating_sub(1).min(16);
        self.next_try = Some(now + RETRY_FIRST.saturating_mul(factor).min(RETRY_MAX));
    }

    /// An attempt went through without error: retry at the normal pace again. What was alerted
    /// is remembered, so a forge that fails on and off does not repeat the same alert.
    pub fn recovered(&mut self) {
        self.failures = 0;
        self.next_try = None;
    }
}

/// Merge style for `repo`: `configured` when the forge allows it, else the first allowed one.
///
/// # Errors
/// [`MergeError::NoMethod`], or a forge error.
pub async fn resolve_style(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    configured: MergeMethod,
    from_repo: bool,
) -> Result<Style, MergeError> {
    let options = forge.merge_options(repo).await?;
    style_from_options(configured, from_repo, options)
}

fn style_from_options(
    configured: MergeMethod,
    from_repo: bool,
    options: MergeOptions,
) -> Result<Style, MergeError> {
    let method = choose_method(configured, &options).ok_or(MergeError::NoMethod)?;
    Ok(Style {
        method,
        auto_merge: options.auto_merge,
        reason: describe_style(configured, from_repo, method),
        extra_checks: Vec::new(),
        linear: options.linear,
        ci_grace: DEFAULT_CI_GRACE,
        update_always: false,
        own_checks: Vec::new(),
        reviewed_head: None,
        approved_head: None,
        prepare_only: false,
    })
}

type OptionsCache = std::collections::HashMap<(String, String), (Instant, MergeOptions)>;

fn options_fresh(age: Duration) -> bool {
    age < Duration::from_secs(300)
}

fn options_cache() -> &'static std::sync::Mutex<OptionsCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<OptionsCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(std::sync::Mutex::default)
}

/// Repository merge permissions, cached for five minutes per account and repository URL.
/// Errors are never cached; settings changes become visible after expiry or a merge refusal.
///
/// # Errors
/// The forge cannot read settings, or no supported method is allowed.
pub async fn resolve_style_cached(
    account: &str,
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    configured: MergeMethod,
    from_repo: bool,
) -> Result<Style, MergeError> {
    if repo.html_url.is_empty() {
        return resolve_style(forge, repo, configured, from_repo).await;
    }
    let key = (account.to_owned(), repo.html_url.clone());
    let known = options_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
        .filter(|(at, _)| options_fresh(at.elapsed()))
        .map(|(_, options)| options.clone());
    let options = if let Some(options) = known {
        options
    } else {
        let options = forge.merge_options(repo).await?;
        let mut cache = options_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.retain(|_, (at, _)| options_fresh(at.elapsed()));
        cache.insert(key, (Instant::now(), options.clone()));
        options
    };
    style_from_options(configured, from_repo, options)
}

fn forget_options(repo: &Repo) {
    options_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|(_, url), _| url != &repo.html_url);
}

/// Resolves the style (default setting) and merges; see [`merge_with_style`].
///
/// # Errors
/// As [`resolve_style`] and [`merge_with_style`].
pub async fn merge_when_ready(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    pull: u64,
    work: WorkItem,
    configured: MergeMethod,
) -> Result<MergeOutcome, MergeError> {
    let style = resolve_style(forge, repo, configured, false).await?;
    merge_with_style(forge, repo, pull, work, &style, &mut HeadClock::default()).await
}

/// Merges pull `pull` of `repo` (working on `work`: closes the issue when `work` is
/// [`WorkItem::Issue`], leaves no separate issue to close when `work` is [`WorkItem::Pull`]). Safe
/// to call repeatedly: a pending state returns [`MergeOutcome::Waiting`] without side effects.
/// `clock` remembers when the current head was first seen (keep one per pull across attempts) for
/// the CI grace period.
///
/// # Errors
/// A forge error. A refused merge (head moved, conflict) is `Forge(Rejected)` and the caller
/// starts the next round with a fresh head; when the refused branch is also behind its base the
/// outcome is [`MergeOutcome::Behind`] instead.
pub async fn merge_with_style(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    pull: u64,
    work: WorkItem,
    style: &Style,
    clock: &mut HeadClock,
) -> Result<MergeOutcome, MergeError> {
    let method = style.method;
    // A pull request without a changed file is never merged (#1880); a forge that does not say
    // goes on as before.
    if forge.pull_changed_files(repo, pull).await.ok().flatten() == Some(0) {
        return Ok(MergeOutcome::Empty);
    }
    let needs_base = needs_current_base(method) || style.linear || style.update_always;
    let up_to_date = if needs_base {
        forge.is_up_to_date(repo, pull).await?
    } else {
        true
    };
    if !up_to_date {
        return behind(forge, repo, pull, style).await;
    }
    // Read the head first, then the checks of that head; the pinned merge fails when it moved.
    let sha = forge.pull_head_sha(repo, pull).await?;
    if style.reviewed_head.as_ref().is_some_and(|h| *h != sha)
        || style.approved_head.as_ref().is_some_and(|h| *h != sha)
    {
        // A head the review or approval policy has not cleared: that check comes first.
        return Ok(MergeOutcome::Waiting);
    }
    let mut required = forge.required_checks(repo, pull).await?;
    // Gitoodo's own checks gate only where the forge requires them.
    let gates =
        |name: &String| !style.own_checks.contains(name) || style.extra_checks.contains(name);
    required.reported.retain(|c| gates(&c.name));
    if !required.required_known {
        required.checks.retain(|c| gates(&c.name));
    }
    let forge_requires_checks = required.required_known && !required.checks.is_empty();
    // A required check without any status while nothing reported runs (#2064): read before the
    // gate takes the checks over.
    let missing = if forge_requires_checks && !required.any_reported_pending() {
        required.missing()
    } else {
        Vec::new()
    };
    // Without checks the forge requires, every reported one gates: an unprotected base branch
    // (or protection only by rules the forge does not reveal) must not merge red CI.
    let gate = if forge_requires_checks {
        required
    } else {
        crate::model::RequiredChecks {
            checks: required.reported.clone(),
            ..required
        }
    }
    .with_extra(&style.extra_checks);
    let age = clock.age(&sha, Instant::now());
    let mut facts = MergeFacts {
        method,
        linear: style.linear,
        try_auto_merge: style.auto_merge
            && !clock.auto_merge_refused(method)
            && !style.prepare_only
            && style.extra_checks.is_empty()
            && style.reviewed_head.is_none()
            && style.approved_head.is_none(),
        up_to_date,
        checks: gate.state(),
        forge_requires_checks,
        grace_over: age >= style.ci_grace,
    };
    if decide(facts) == MergeDecision::AutoMerge {
        match forge.enable_auto_merge(repo, pull, method).await {
            Ok(()) => return Ok(MergeOutcome::AutoMergeEnabled { method }),
            // Not available for this pull: merge by hand.
            Err(err @ ForgeError::Rejected { .. }) => {
                if options_refused(&err) {
                    forget_options(repo);
                    clock.refuse_auto_merge(method);
                }
                facts.try_auto_merge = false;
            }
            Err(err) => return Err(err.into()),
        }
    }
    match decide(facts) {
        MergeDecision::MergeNow => {}
        MergeDecision::ChecksFailed => return Ok(MergeOutcome::ChecksFailed),
        MergeDecision::Behind => return behind(forge, repo, pull, style).await,
        MergeDecision::Wait | MergeDecision::AutoMerge => {
            if missing.is_empty() || !missing_checks_due(age, style.ci_grace) {
                return Ok(MergeOutcome::Waiting);
            }
            // Styles that need the base read it above already (and returned when behind); for
            // the others a branch behind its base gets an update first, whose push runs CI again.
            let behind = if needs_base {
                false
            } else {
                !forge.is_up_to_date(repo, pull).await?
            };
            return Ok(MergeOutcome::ChecksMissing {
                names: missing,
                behind,
            });
        }
    }
    if style.prepare_only {
        // Without calling merge_pull, still surface a merge conflict so the worker/update flow
        // resolves it (#2377).
        if let Ok(pulls) = forge.open_pulls(repo).await
            && pulls
                .iter()
                .find(|p| p.number == pull)
                .is_some_and(|p| p.mergeable == crate::model::Mergeable::Conflict)
        {
            return behind(forge, repo, pull, style).await;
        }
        return Ok(MergeOutcome::Ready);
    }
    match forge.merge_pull(repo, pull, method, Some(&sha)).await {
        Ok(()) => {}
        // A refusal of a branch that lacks the base (conflict, "branch must be up to date",
        // GitLab's 406) is fixed by updating it; any other refusal stays an error.
        Err(err @ ForgeError::Rejected { .. }) => {
            if options_refused(&err) {
                forget_options(repo);
            }
            if forge.is_up_to_date(repo, pull).await.unwrap_or(true) {
                return Err(err.into());
            }
            return behind(forge, repo, pull, style).await;
        }
        Err(err) => return Err(err.into()),
    }
    match work {
        WorkItem::Issue(issue) => match close_issue(forge, repo, issue).await {
            Ok(()) => Ok(MergeOutcome::Merged { method, sha }),
            // The merge went through; only the issue stays open until its dependencies close.
            Err(err) if is_dependency_refusal(&err) => {
                Ok(MergeOutcome::MergedWaiting { method, sha })
            }
            Err(err) => Err(err.into()),
        },
        WorkItem::Pull(_) => Ok(MergeOutcome::Merged { method, sha }),
    }
}

/// Whether the forge refused a close or a merge because the issue still has open dependencies
/// of its own dependency feature (Forgejo and Gitea: `412 cannot close this issue because it
/// still has open dependencies`). Never a conflict, a moving base or a failed update: the issue
/// waits for those dependencies.
#[must_use]
pub fn is_dependency_refusal(err: &ForgeError) -> bool {
    match err {
        ForgeError::Rejected { status, message } => {
            let text = message.to_lowercase();
            text.contains("open dependencies") || (*status == 412 && text.contains("dependenc"))
        }
        _ => false,
    }
}

/// The branch lacks the base. A linear GitLab project rebases it itself (asynchronously, the
/// new head is awaited like a push); a branch it cannot rebase (conflict) and every other forge
/// get [`MergeOutcome::Behind`], the local update.
async fn behind(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    pull: u64,
    style: &Style,
) -> Result<MergeOutcome, MergeError> {
    let method = style.method;
    if !style.linear {
        return Ok(MergeOutcome::Behind { method });
    }
    match forge.rebase_pull(repo, pull).await {
        Ok(()) => Ok(MergeOutcome::Waiting),
        Err(ForgeError::Rejected { .. }) => Ok(MergeOutcome::Behind { method }),
        Err(err) => Err(err.into()),
    }
}

/// Closes the issue after the merge (also the follow-up of [`MergeOutcome::AutoMergeEnabled`]).
///
/// # Errors
/// Forge error.
pub async fn close_issue(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    issue: u64,
) -> Result<(), ForgeError> {
    forge.close_issue(repo, issue, IssueKind::Issue).await
}

/// What a watched pull request turned into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watched {
    Open,
    /// Merged (by auto-merge, a human or this dispatcher); `closed_issue` when this call had to
    /// close the issue because the forge did not.
    Merged {
        closed_issue: bool,
    },
    /// Merged, but the forge refuses to close the issue while its dependencies are open
    /// ([`MergeOutcome::MergedWaiting`]).
    MergedWaiting,
    /// Closed without a merge: a human has to decide.
    Closed,
}

/// One look at a pull request whose merge is not ours to perform (auto-merge enabled, merge
/// gate off): once it is merged the issue is closed (idempotent, also when the forge closed it
/// itself).
///
/// # Errors
/// Forge error; the caller looks again next round.
pub async fn watch_pull(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    pull: u64,
    work: WorkItem,
) -> Result<Watched, ForgeError> {
    Ok(match forge.pull_state(repo, pull).await? {
        PullState::Open => Watched::Open,
        PullState::Closed => Watched::Closed,
        PullState::Merged => match work {
            WorkItem::Issue(issue) => match close_issue_if_open(forge, repo, issue).await {
                Ok(closed_issue) => Watched::Merged { closed_issue },
                Err(err) if is_dependency_refusal(&err) => Watched::MergedWaiting,
                Err(err) => return Err(err),
            },
            WorkItem::Pull(_) => Watched::Merged {
                closed_issue: false,
            },
        },
    })
}

/// An open pull request of a still open work item that a restarted dispatcher takes up again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovered {
    pub pull: u64,
    pub work: WorkItem,
    pub title: String,
    /// The pull request's own branch, which the dispatcher updates and merges.
    pub branch: String,
}

/// Whether `branch` is the one the dispatcher makes for `issue` (`<prefix>/<issue>-<slug>`). A
/// person's branch that closes the same issue is not: the dispatcher never rewrites or merges it.
#[must_use]
pub fn dispatcher_branch(branch: &str, prefix: &str, issue: u64) -> bool {
    let own = format!("{}/{issue}", prefix.trim_end_matches('/'));
    branch == own
        || branch
            .strip_prefix(&own)
            .is_some_and(|rest| rest.starts_with('-'))
}

/// Open pull requests that wait for the gate or the merge, rebuilt from the forge after a
/// restart: the pull comes from the dispatcher's own branch for an issue (`branch_prefix`, see
/// [`dispatcher_branch`]) that is still open, does not wait for a person (`needs-human`,
/// `stalled`) and that this host has a worktree for (`ours`), one entry per issue.
///
/// # Errors
/// Forge error.
pub async fn recover_pulls(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    branch_prefix: &str,
    ours: &(dyn Fn(u64) -> bool + Sync),
) -> Result<Vec<Recovered>, ForgeError> {
    use crate::service_rpc::Flag;
    let waits = |l: &String| l == Flag::NeedsHuman.label() || l == Flag::Stalled.label();
    let mut found: Vec<Recovered> = Vec::new();
    for pull in forge.open_pulls(repo).await? {
        for issue in pull.linked_issues.iter().copied().filter(|n| ours(*n)) {
            if found.iter().any(|r| r.work == WorkItem::Issue(issue))
                || !dispatcher_branch(&pull.head_branch, branch_prefix, issue)
            {
                continue;
            }
            let item = forge.get_issue(repo, issue, IssueKind::Issue).await?;
            if item.open && !item.labels.iter().any(waits) {
                found.push(Recovered {
                    pull: pull.number,
                    work: WorkItem::Issue(issue),
                    title: item.title,
                    branch: pull.head_branch.clone(),
                });
            }
        }
    }
    Ok(found)
}

/// After a merge nobody here performed (auto-merge, a human): closes the issue unless the forge
/// already closed it through `Closes #n`. `true` when this call closed it.
///
/// # Errors
/// Forge error.
pub async fn close_issue_if_open(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    issue: u64,
) -> Result<bool, ForgeError> {
    if !forge.get_issue(repo, issue, IssueKind::Issue).await?.open {
        return Ok(false);
    }
    close_issue(forge, repo, issue).await?;
    Ok(true)
}

/// Longest pull request description [`close_empty`] carries over as the issue's summary, in
/// characters.
pub const EMPTY_SUMMARY_CHARS: usize = 4000;

/// The note on a pull request without a changed file that [`close_empty`] closes (#1880), in
/// `locale`, the language on the forge (#1889).
#[must_use]
pub fn empty_pull_note(locale: Locale, issue: u64) -> String {
    let t = close_texts::texts(locale);
    crate::authorship::mark(&close_texts::fill(
        t.empty_pull,
        &[("issue", &issue.to_string())],
    ))
}

/// The note that closes the issue of an empty pull request (#1880), in `locale` (#1889): what
/// happened, then the pull request's description as it is (Gitoodo markers defused, capped). It
/// ends with the [`crate::authorship::AUTO_MARKER`].
#[must_use]
pub fn empty_issue_note(locale: Locale, pull: u64, description: &str) -> String {
    let t = close_texts::texts(locale);
    let text = description.trim().replace("<!--", "&lt;!--");
    let mut summary: String = text.chars().take(EMPTY_SUMMARY_CHARS).collect();
    if text.chars().count() > EMPTY_SUMMARY_CHARS {
        summary.push('…');
    }
    if summary.is_empty() {
        t.no_description.clone_into(&mut summary);
    }
    let head = close_texts::fill(t.empty_issue, &[("pull", &pull.to_string())]);
    crate::authorship::mark(&format!("{head}\n\n{summary}"))
}

/// Closes pull request `pull`, which changes no file (#1880), and (when `work` is an issue) its
/// issue: a note on each ([`empty_pull_note`], [`empty_issue_note`] with the pull request's
/// description), then the closes, the pull request first. Both notes are in the language on the
/// forge for the issue (#1889): `locale` maps the item's title and body to it. Idempotent: a pull
/// request or issue that is closed already is left as it is. The notes come before the closes, so
/// the reason is there even when a close fails.
///
/// # Errors
/// Forge error; the caller tries again on its next round.
pub async fn close_empty(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    pull: u64,
    work: WorkItem,
    locale: &(dyn Fn(&str) -> Locale + Sync),
) -> Result<(), ForgeError> {
    let item = forge.get_issue(repo, pull, IssueKind::Pull).await?;
    match work {
        WorkItem::Issue(issue) => {
            let target = forge.get_issue(repo, issue, IssueKind::Issue).await?;
            let locale = locale(&format!("{}\n\n{}", target.title, target.body));
            if item.open {
                forge
                    .post_comment(repo, pull, IssueKind::Pull, &empty_pull_note(locale, issue))
                    .await?;
                forge.close_issue(repo, pull, IssueKind::Pull).await?;
            }
            if target.open {
                forge
                    .post_comment(
                        repo,
                        issue,
                        IssueKind::Issue,
                        &empty_issue_note(locale, pull, &item.body),
                    )
                    .await?;
                close_issue(forge, repo, issue).await?;
            }
        }
        WorkItem::Pull(_) => {
            if item.open {
                forge.close_issue(repo, pull, IssueKind::Pull).await?;
            }
        }
    }
    Ok(())
}

/// The note on an older pull request that [`close_superseded`] closes (#1702), in `locale`, the
/// language on the forge (#1890).
#[must_use]
pub fn superseded_note(locale: Locale, issue: u64, merged: u64) -> String {
    crate::authorship::mark(&note_texts::fill(
        note_texts::texts(locale).superseded,
        &[
            ("issue", &issue.to_string()),
            ("merged", &merged.to_string()),
        ],
    ))
}

/// The note on a pull request whose branch Gitoodo could not bring up to date with `base`:
/// conflicts in `files` (each shown as given), in `locale` (#1890).
#[must_use]
pub fn conflict_note(locale: Locale, base: &str, files: &[String]) -> String {
    crate::authorship::mark(&note_texts::fill(
        note_texts::texts(locale).conflict,
        &[("base", base), ("files", &files.join(", "))],
    ))
}

/// After pull request `merged` finished `issue`: closes the other open pull requests of the
/// repo that name `issue` (`Closes #N`), each with [`superseded_note`], so stale attempts with
/// red checks or conflicts stop waiting for review (#1702). A pull request that also names
/// another issue still open stays: it carries more than this one. Branches are not deleted. The
/// note is in the language on the forge for `issue` (#1890): `locale` maps its title and body to
/// it. Returns the closed numbers, ascending.
///
/// # Errors
/// Forge error on the listing; a failure on one pull request is skipped, the rest go on.
pub async fn close_superseded(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    issue: u64,
    merged: u64,
    locale: &(dyn Fn(&str) -> Locale + Sync),
) -> Result<Vec<u64>, ForgeError> {
    let mut closed = Vec::new();
    let mut language = None;
    for pull in forge.open_pulls(repo).await? {
        if pull.number == merged || !pull.linked_issues.contains(&issue) {
            continue;
        }
        let mut carries_more = false;
        for other in pull.linked_issues.iter().copied().filter(|n| *n != issue) {
            // Unknown counts as open: closing someone's work needs certainty.
            if forge
                .get_issue(repo, other, IssueKind::Issue)
                .await
                .map_or(true, |i| i.open)
            {
                carries_more = true;
                break;
            }
        }
        if carries_more {
            continue;
        }
        // Read once, and only when a pull request is to be closed; unreadable: the forge setting
        // alone decides.
        let lang = if let Some(lang) = language {
            lang
        } else {
            let text = forge
                .get_issue(repo, issue, IssueKind::Issue)
                .await
                .map(|i| format!("{}\n\n{}", i.title, i.body))
                .unwrap_or_default();
            let lang = locale(&text);
            language = Some(lang);
            lang
        };
        let note = superseded_note(lang, issue, merged);
        if forge
            .post_comment(repo, pull.number, IssueKind::Pull, &note)
            .await
            .is_err()
        {
            continue;
        }
        if forge
            .close_issue(repo, pull.number, IssueKind::Pull)
            .await
            .is_ok()
        {
            closed.push(pull.number);
        }
    }
    closed.sort_unstable();
    Ok(closed)
}

/// The note on Gitoodo's pull request that [`close_orphaned`] closes (#2594), in `locale`.
#[must_use]
pub fn orphaned_note(locale: Locale, issue: u64) -> String {
    crate::authorship::mark(&note_texts::fill(
        note_texts::texts(locale).orphaned,
        &[("issue", &issue.to_string())],
    ))
}

/// How long an issue stays closed before [`close_orphaned`] closes Gitoodo's pull request for
/// it: a reopen within that time keeps the pull request.
pub const ORPHAN_GRACE: time::Duration = time::Duration::hours(1);

/// Closes Gitoodo's open pull requests whose issues were closed without them (#2594): a worker
/// that found nothing to change after it had opened one, a person or another session that
/// closed the issue while the worker still ran. Nothing else ever looks at such a pull request,
/// so it would stay open for good. Only a pull request from Gitoodo's own branch for one of its
/// issues (`<branch_prefix>/<n>-…`, [`dispatcher_branch`]) is touched, and only when every issue
/// it names is closed and the last change of each is [`ORPHAN_GRACE`] before `now`; an issue
/// that cannot be read counts as open. Each gets [`orphaned_note`] in the language on the forge
/// for its first issue (#1890); branches are not deleted. Returns the closed numbers, ascending.
///
/// # Errors
/// The open pull requests could not be listed.
pub async fn close_orphaned(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    branch_prefix: &str,
    now: time::OffsetDateTime,
    locale: &(dyn Fn(&str) -> Locale + Sync),
) -> Result<Vec<u64>, ForgeError> {
    let mut closed = Vec::new();
    for pull in forge.open_pulls(repo).await? {
        let Some(&first) = pull.linked_issues.first() else {
            continue;
        };
        if !pull
            .linked_issues
            .iter()
            .any(|n| dispatcher_branch(&pull.head_branch, branch_prefix, *n))
        {
            continue;
        }
        let mut text = None;
        let mut done = true;
        for number in pull.linked_issues.iter().copied() {
            match forge.get_issue(repo, number, IssueKind::Issue).await {
                Ok(issue) if !issue.open && issue.updated_at + ORPHAN_GRACE <= now => {
                    if number == first {
                        text = Some(format!("{}\n\n{}", issue.title, issue.body));
                    }
                }
                _ => {
                    done = false;
                    break;
                }
            }
        }
        if !done {
            continue;
        }
        let note = orphaned_note(locale(&text.unwrap_or_default()), first);
        if forge
            .post_comment(repo, pull.number, IssueKind::Pull, &note)
            .await
            .is_err()
        {
            continue;
        }
        if forge
            .close_issue(repo, pull.number, IssueKind::Pull)
            .await
            .is_ok()
        {
            closed.push(pull.number);
        }
    }
    closed.sort_unstable();
    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ChecksState::{Failure, Pending, Success};
    use MergeDecision as D;
    use MergeMethod::{FastForward, Merge, Squash};

    #[tokio::test]
    async fn merge_options_are_cached_per_account_and_refreshed_after_refusal() {
        use wiremock::{
            Mock, MockServer, ResponseTemplate,
            matchers::{method, path},
        };
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"allow_squash_merge": true})),
            )
            .expect(3)
            .mount(&server)
            .await;
        let forge = crate::forge::gitea::GiteaAdapter::new(&server.uri(), "t").unwrap();
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            forge_id: 1,
            html_url: format!("{}/o/r", server.uri()),
            size_kb: None,
        };
        for configured in [FastForward, Merge, Squash] {
            assert_eq!(
                resolve_style_cached("a", &forge, &repo, configured, false)
                    .await
                    .unwrap()
                    .method,
                Squash
            );
        }
        resolve_style_cached("b", &forge, &repo, Merge, false)
            .await
            .unwrap();
        forget_options(&repo);
        assert_eq!(
            resolve_style_cached("a", &forge, &repo, Merge, true)
                .await
                .unwrap()
                .method,
            Squash
        );
        forget_options(&repo);
    }

    #[tokio::test]
    async fn auto_merge_405_is_not_retried_while_checks_are_pending() {
        use wiremock::{
            Mock, MockServer, ResponseTemplate,
            matchers::{method, path},
        };
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"allow_squash_merge": true})),
            )
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/pulls/3"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "number": 3,
                "state": "open",
                "merged": false,
                "changed_files": 1,
                "mergeable": true,
                "head": {"sha": "deadbeef"},
                "base": {"ref": "dev"}
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/branch_protections"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                    "branch_name": "dev",
                    "enable_status_check": true,
                    "status_check_contexts": ["ci"]
                }])),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/commits/deadbeef/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "state": "pending",
                "statuses": [{"context": "ci", "status": "pending"}]
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v1/repos/o/r/pulls/3/merge"))
            .respond_with(
                ResponseTemplate::new(405)
                    .set_body_json(serde_json::json!({"message": "auto-merge not allowed"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let forge = crate::forge::gitea::GiteaAdapter::new(&server.uri(), "t").unwrap();
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            forge_id: 1,
            html_url: format!("{}/o/r", server.uri()),
            size_kb: None,
        };
        let mut clock = HeadClock::default();
        for _ in 0..2 {
            let style = resolve_style_cached("a", &forge, &repo, Squash, false)
                .await
                .unwrap();
            let outcome =
                merge_with_style(&forge, &repo, 3, WorkItem::Issue(1), &style, &mut clock)
                    .await
                    .unwrap();
            assert_eq!(outcome, MergeOutcome::Waiting);
        }
        forget_options(&repo);
    }

    /// The 412 of Forgejo and Gitea for a close with open dependencies is a wait, never a
    /// conflict or a moving base.
    #[test]
    fn a_dependency_refusal_is_recognised() {
        let refusal = ForgeError::Rejected {
            status: 412,
            message: "cannot close this issue because it still has open dependencies".into(),
        };
        assert!(is_dependency_refusal(&refusal));
        assert_ne!(
            failure_cause(&MergeError::Forge(refusal)),
            MergeCause::Conflict
        );
        assert!(!is_dependency_refusal(&ForgeError::Rejected {
            status: 412,
            message: "precondition failed".into(),
        }));
        assert!(!is_dependency_refusal(&ForgeError::NotFound));
    }

    fn options(methods: &[MergeMethod]) -> MergeOptions {
        MergeOptions {
            methods: methods.to_vec(),
            auto_merge: false,
            linear: false,
        }
    }

    #[test]
    fn method_table() {
        for (configured, allowed, want) in [
            (Squash, vec![Squash, Merge], Some(Squash)),
            (Squash, vec![FastForward], Some(FastForward)),
            (FastForward, vec![Merge, FastForward], Some(FastForward)),
            (FastForward, vec![Merge, Squash], Some(Squash)),
            (Squash, vec![Merge, FastForward], Some(FastForward)),
            (Squash, vec![], None),
        ] {
            assert_eq!(choose_method(configured, &options(&allowed)), want);
        }
    }

    #[test]
    fn update_and_style_tables() {
        for (method, want) in [
            (FastForward, UpdateKind::Rebase),
            (MergeMethod::Rebase, UpdateKind::Rebase),
            (Squash, UpdateKind::MergeBase),
            (Merge, UpdateKind::MergeBase),
        ] {
            assert_eq!(update_kind(method), want);
        }
        assert_eq!(
            describe_style(Squash, true, Squash),
            "squash (repo setting)"
        );
        assert_eq!(
            describe_style(FastForward, false, Squash),
            "squash (dispatcher default fast-forward is not allowed by the forge)"
        );
    }

    #[test]
    fn decision_table() {
        let base = MergeFacts {
            method: Squash,
            linear: false,
            try_auto_merge: false,
            up_to_date: true,
            checks: Success,
            forge_requires_checks: true,
            grace_over: false,
        };
        for (facts, want) in [
            (base, D::MergeNow),
            // Squash and merge commit take a stale branch; fast-forward-only and rebase do not.
            (
                MergeFacts {
                    up_to_date: false,
                    ..base
                },
                D::MergeNow,
            ),
            (
                MergeFacts {
                    method: Merge,
                    up_to_date: false,
                    ..base
                },
                D::MergeNow,
            ),
            (
                MergeFacts {
                    method: MergeMethod::Rebase,
                    up_to_date: false,
                    ..base
                },
                D::Behind,
            ),
            (
                MergeFacts {
                    method: FastForward,
                    up_to_date: false,
                    ..base
                },
                D::Behind,
            ),
            (
                MergeFacts {
                    method: FastForward,
                    up_to_date: false,
                    try_auto_merge: true,
                    ..base
                },
                D::Behind,
            ),
            (
                MergeFacts {
                    method: FastForward,
                    ..base
                },
                D::MergeNow,
            ),
            (
                MergeFacts {
                    try_auto_merge: true,
                    ..base
                },
                D::AutoMerge,
            ),
            // Auto-merge only where the forge itself requires checks: else it merges red CI.
            (
                MergeFacts {
                    try_auto_merge: true,
                    forge_requires_checks: false,
                    checks: Pending,
                    ..base
                },
                D::Wait,
            ),
            (
                MergeFacts {
                    try_auto_merge: true,
                    checks: Failure,
                    ..base
                },
                D::ChecksFailed,
            ),
            // A linear GitLab project needs the base for squash and merge commits too.
            (
                MergeFacts {
                    linear: true,
                    up_to_date: false,
                    ..base
                },
                D::Behind,
            ),
            (
                MergeFacts {
                    checks: Pending,
                    ..base
                },
                D::Wait,
            ),
            (
                MergeFacts {
                    checks: Failure,
                    ..base
                },
                D::ChecksFailed,
            ),
            // No check reported at all: wait for CI to show up, merge after the grace period.
            (
                MergeFacts {
                    checks: ChecksState::None,
                    forge_requires_checks: false,
                    ..base
                },
                D::Wait,
            ),
            (
                MergeFacts {
                    checks: ChecksState::None,
                    forge_requires_checks: false,
                    grace_over: true,
                    ..base
                },
                D::MergeNow,
            ),
        ] {
            assert_eq!(decide(facts), want, "{facts:?}");
        }
    }

    #[test]
    fn head_clock_restarts_on_a_new_head() {
        let t0 = Instant::now();
        let mut clock = HeadClock::default();
        assert_eq!(clock.age("a", t0), Duration::ZERO);
        assert_eq!(
            clock.age("a", t0 + Duration::from_secs(90)),
            Duration::from_secs(90)
        );
        assert_eq!(
            clock.age("b", t0 + Duration::from_secs(100)),
            Duration::ZERO
        );
        assert_eq!(
            clock.age("b", t0 + Duration::from_secs(130)),
            Duration::from_secs(30)
        );
    }

    #[test]
    fn failure_causes_are_categories() {
        let rejected = |status: u16, message: &str| {
            MergeError::Forge(ForgeError::Rejected {
                status,
                message: message.to_owned(),
            })
        };
        for (err, want) in [
            (
                MergeError::Forge(ForgeError::Unauthorized),
                MergeCause::Auth,
            ),
            (
                MergeError::Forge(ForgeError::Forbidden {
                    missing_scope: None,
                }),
                MergeCause::Auth,
            ),
            (
                rejected(406, "Branch cannot be merged"),
                MergeCause::NotAcceptable,
            ),
            (
                rejected(405, "Required status check \"ci\" is expected."),
                MergeCause::Protection,
            ),
            (
                rejected(405, "Pull Request is not mergeable"),
                MergeCause::Protection,
            ),
            (
                rejected(409, "Head branch was modified"),
                MergeCause::Conflict,
            ),
            (rejected(422, "merge conflict"), MergeCause::Conflict),
            (rejected(422, "Validation Failed"), MergeCause::Other),
            (
                MergeError::Forge(ForgeError::server(502)),
                MergeCause::Server,
            ),
            (
                MergeError::Forge(ForgeError::Unreachable),
                MergeCause::Server,
            ),
            (MergeError::NoMethod, MergeCause::Other),
            // #1880: Forgejo's busy answer is no protection refusal.
            (rejected(405, "Please try again later"), MergeCause::Server),
        ] {
            assert_eq!(failure_cause(&err), want, "{err}");
        }
    }

    /// #1880: the whispaste answers: a 500 is a server error, the 405 "Please try again later"
    /// after it is a busy forge; a real protection refusal stays one.
    #[test]
    fn busy_and_server_answers_are_no_protection_refusal() {
        let rejected = |status: u16, message: &str| {
            MergeError::Forge(ForgeError::Rejected {
                status,
                message: message.to_owned(),
            })
        };
        assert_eq!(
            failure_kind(&rejected(405, "Please try again later")),
            FailureKind::Busy
        );
        assert_eq!(
            failure_kind(&rejected(423, "the pull request is being merged")),
            FailureKind::Busy
        );
        assert_eq!(
            failure_kind(&MergeError::Forge(ForgeError::Server {
                status: 500,
                message: "squash merge failed".into(),
            })),
            FailureKind::ServerError
        );
        assert_eq!(
            failure_kind(&rejected(405, "User not allowed to merge PR")),
            FailureKind::Other(MergeCause::Protection)
        );
        assert_eq!(
            failure_kind(&rejected(405, "Not all required status checks successful")),
            FailureKind::Other(MergeCause::Protection)
        );
        // A 400 that happens to say "try again" is no busy answer.
        assert!(!is_busy(&ForgeError::Rejected {
            status: 400,
            message: "Please try again later".into()
        }));
    }

    /// #1880: the notes of an empty pull request carry its description over and end with the
    /// automation marker; Gitoodo markers in the description are defused. #1889: they are written
    /// in the language on the forge, the description as it is.
    #[test]
    fn the_empty_pull_notes_carry_the_description() {
        let description =
            "Schließt #56.\n\nKeine Codeänderung. <!-- gitoodo:question -->\n\nCloses #56";
        let note = empty_issue_note(Locale::En, 2129, description);
        assert!(note.contains("pull request #2129 changes no"), "{note}");
        assert!(
            note.contains("Keine Codeänderung. &lt;!-- gitoodo:question -->"),
            "{note}"
        );
        assert!(note.ends_with(crate::authorship::AUTO_MARKER), "{note}");
        let empty = empty_issue_note(Locale::En, 3, "  ");
        assert!(empty.contains("has no description"), "{empty}");
        let long = empty_issue_note(Locale::En, 3, &"x".repeat(EMPTY_SUMMARY_CHARS + 10));
        assert!(long.contains('…') && !long.contains(&"x".repeat(EMPTY_SUMMARY_CHARS + 1)));
        let pull = empty_pull_note(Locale::En, 56);
        assert!(
            pull.contains("changes no file") && pull.contains("closes #56"),
            "{pull}"
        );
        assert!(pull.ends_with(crate::authorship::AUTO_MARKER));

        // German and Arabic: `close_texts` (#1889).
        for locale in Locale::ALL {
            let pull = empty_pull_note(locale, 56);
            let issue = empty_issue_note(locale, 2129, "");
            assert!(
                pull.contains("#56") && !pull.contains('{'),
                "{locale:?}: {pull}"
            );
            assert!(
                issue.contains("#2129") && !issue.contains('{'),
                "{locale:?}: {issue}"
            );
        }
    }

    /// #1880: "405 then success": a busy forge is retried quietly and the next call merges; a
    /// run of 500s makes the card only at the third, a merge call that goes through takes it away,
    /// and a real protection refusal is read as before.
    #[test]
    fn busy_and_server_failures_retry_quietly_and_a_run_of_500s_makes_a_card() {
        let t0 = Instant::now();
        let busy = MergeError::Forge(ForgeError::Rejected {
            status: 405,
            message: "Please try again later".into(),
        });
        let server = MergeError::Forge(ForgeError::Server {
            status: 500,
            message: "squash failed".into(),
        });
        let mut retry = MergeRetry::default();
        assert_eq!(retry.failed(&busy, t0), AfterFailure::Retry);
        assert!(!retry.due(t0), "backed off");
        assert!(retry.due(t0 + RETRY_FIRST));
        assert!(
            !retry.answered(),
            "the merge went through: no card to take away"
        );
        assert!(retry.due(t0));

        for want in [
            AfterFailure::Retry,
            AfterFailure::Retry,
            AfterFailure::ServerCard,
            AfterFailure::ServerCard,
        ] {
            assert_eq!(retry.failed(&server, t0), want);
        }
        // A busy answer in between neither counts nor ends the run.
        assert_eq!(retry.failed(&busy, t0), AfterFailure::Retry);
        assert_eq!(retry.server_errors, 4);
        assert!(retry.answered(), "the card goes");
        assert_eq!(retry.server_errors, 0);

        let refused = MergeError::Forge(ForgeError::Rejected {
            status: 405,
            message: "User not allowed to merge PR".into(),
        });
        assert_eq!(retry.failed(&server, t0), AfterFailure::Retry);
        assert_eq!(retry.failed(&refused, t0), AfterFailure::Refused);
        assert_eq!(retry.server_errors, 0, "another answer ends the run");
        let gone = MergeError::Forge(ForgeError::Unreachable);
        assert_eq!(
            retry.failed(&gone, t0),
            AfterFailure::Alert(MergeCause::Server)
        );
        assert_eq!(
            retry.failed(&gone, t0),
            AfterFailure::Quiet(MergeCause::Server)
        );
    }

    #[test]
    fn a_persistent_failure_backs_off_and_alerts_once() {
        let t0 = Instant::now();
        let mut b = MergeBackoff::default();
        assert!(b.due(t0));
        // First failure: alerted, next try after a minute.
        assert!(b.failed(MergeCause::Server, t0));
        assert!(!b.due(t0 + Duration::from_secs(59)));
        assert!(b.due(t0 + RETRY_FIRST));
        // The same cause again: no new alert, the delay doubles.
        let t1 = t0 + RETRY_FIRST;
        assert!(!b.failed(MergeCause::Server, t1));
        assert!(!b.due(t1 + Duration::from_secs(119)));
        assert!(b.due(t1 + Duration::from_secs(120)));
        // The delay is capped.
        let mut t = t1;
        for _ in 0..20 {
            t += RETRY_MAX;
            b.failed(MergeCause::Server, t);
        }
        assert!(b.due(t + RETRY_MAX));
        // Another cause is alerted at once.
        assert!(b.failed(MergeCause::Auth, t));
        assert!(!b.failed(MergeCause::Auth, t + Duration::from_secs(60)));
        // After the quiet time the same cause is alerted again, then the quiet time doubles.
        assert!(b.failed(MergeCause::Auth, t + REALERT_FIRST));
        assert!(!b.failed(MergeCause::Auth, t + REALERT_FIRST + REALERT_FIRST));
        assert!(b.failed(MergeCause::Auth, t + REALERT_FIRST * 3));
        // A success resets the pace but keeps the alert memory.
        b.recovered();
        assert!(b.due(t + REALERT_FIRST * 3));
        assert!(!b.failed(
            MergeCause::Auth,
            t + REALERT_FIRST * 3 + Duration::from_secs(1)
        ));
    }
    #[test]
    fn transient_retry_doubles_from_the_first_wait() {
        let now = Instant::now();
        let mut retry = MergeBackoff::default();
        retry.wait(now);
        retry.wait(now);
        assert!(!retry.due(now + RETRY_FIRST));
        assert!(retry.due(now + 2 * RETRY_FIRST));
    }

    #[test]
    fn refusal_text_and_status_identify_dependency_errors() {
        for (status, message, want) in [
            (422, "open dependencies", true),
            (412, "dependency prevents closure", true),
            (409, "dependency prevents closure", false),
        ] {
            assert_eq!(
                is_dependency_refusal(&ForgeError::Rejected {
                    status,
                    message: message.into()
                }),
                want
            );
        }
    }

    #[test]
    fn merge_notes_preserve_details_up_to_the_limit() {
        let conflict = conflict_note(Locale::En, "release-1", &["one.rs".into(), "two.rs".into()]);
        assert!(conflict.contains("release-1") && conflict.contains("one.rs, two.rs"));
        let description = "ä".repeat(EMPTY_SUMMARY_CHARS);
        assert!(!empty_issue_note(Locale::En, 8, &description).contains('…'));
        assert!(
            empty_issue_note(Locale::En, 8, &format!("{description}z"))
                .contains(&format!("{description}…"))
        );
    }
    #[test]
    fn merge_option_cache_expires_after_five_minutes() {
        assert!(options_fresh(Duration::from_millis(299_999)));
        assert!(!options_fresh(Duration::from_secs(300)));
    }

    #[test]
    fn missing_checks_and_repeated_failures_have_bounded_waits() {
        assert_eq!(
            checks_missing_after(Duration::ZERO),
            Duration::from_secs(1800)
        );
        assert_eq!(RETRY_MAX, Duration::from_secs(1800));
        assert_eq!(REALERT_FIRST, Duration::from_secs(3600));
        assert_eq!(REALERT_MAX, Duration::from_secs(86_400));
    }
    #[test]
    fn a_busy_merge_does_not_invalidate_the_repository_options() {
        for (status, message, expected) in [
            (405, "method disabled", true),
            (405, "please try again", false),
            (409, "head moved", false),
        ] {
            assert_eq!(
                options_refused(&ForgeError::Rejected {
                    status,
                    message: message.into()
                }),
                expected
            );
        }
    }

    #[test]
    fn a_missing_check_is_due_at_the_configured_deadline() {
        let grace = Duration::from_secs(7200);
        assert!(!missing_checks_due(grace - Duration::from_nanos(1), grace));
        assert!(missing_checks_due(grace, grace));
    }
}
