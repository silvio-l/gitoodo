//! Follow-up issues a worker proposes (spec 8.3): work a worker finds outside its own issue. The
//! worker only proposes (`gitoodo worker follow-up`); the dispatcher checks the proposal and
//! creates the issue with the connected account. The issue carries a back-reference to its parent
//! and the [`MARKER`] with its depth in the follow-up chain. By default it goes straight into the
//! queue; a repo that opted in has the intake ask a trusted person for approval before any worker
//! picks it up (`docs/security.md`, "Worker follow-up issues"). With `--repo` the worker names
//! another repository Gitoodo manages with the same account (#2683, [`target`]): the issue goes
//! there under that repository's own settings and names its parent as `owner/repo#n`.
//! Validation, deduplication, the budget and the depth limit are pure; [`open`] and [`open_in`]
//! hold the forge effects.

use super::catalog::{self, GITOODO};
use super::config::{Config, Profile, RepoState};
use crate::forge::maintenance::RepoLabel;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{IssueKind, IssueQuery, NewIssue, Repo};
use crate::triage::output::Size;
use std::collections::{BTreeMap, VecDeque};

/// Start of the marker in the body of every worker follow-up; the intake and the read model
/// treat an issue carrying it as not approved yet.
pub const MARKER: &str = "<!-- gitoodo:follow-up";
/// Start of the marker in the body of every part of a split issue (#1012, [`super::split`]). Like
/// [`MARKER`] only the dispatcher writes it: worker text is defused by [`validate`].
pub const PART_MARKER: &str = "<!-- gitoodo:part";
/// Longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 200;
/// Largest body the worker may send, in bytes (the footer is added on top).
pub const MAX_BODY_BYTES: usize = 16 * 1024;
/// Follow-ups one worker run may open unless `dispatch.max_follow_ups_per_run` says otherwise.
pub const DEFAULT_MAX_PER_RUN: u32 = 3;
/// Highest value `dispatch.max_follow_ups_per_run` accepts.
pub const MAX_PER_RUN_LIMIT: u32 = 20;
/// Follow-ups per repository and hour over all workers: a ceiling against runaway runs.
pub const MAX_PER_REPO_HOUR: usize = 10;
/// Deepest follow-up chain: a follow-up of an ordinary issue has depth 1, a follow-up of that one
/// depth 2, and so on. A worker on an issue at this depth may not propose another follow-up, so
/// follow-ups of follow-ups cannot loop without end now that they need no approval.
pub const MAX_DEPTH: u32 = 3;
/// Longest label name echoed back in a refusal.
const MAX_LABEL_CHARS: usize = 50;

/// What a worker proposes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub title: String,
    pub body: String,
    /// One kind label that already exists in the repository (`bug`, `documentation` …).
    pub kind: Option<String>,
    /// The worker's estimate of the work, `s`, `m` or `l` (#2534): the issue gets its size label
    /// at once, so triage need not read it and the worker model table applies from the start.
    pub size: Option<String>,
}

/// Where a follow-up comes from: the parent issue and the worker that proposed it.
#[derive(Debug, Clone, Copy)]
pub struct Origin<'a> {
    pub parent: u64,
    pub worker: &'a str,
}

/// Why a proposal was not created. The texts go to the worker as they are: they never carry
/// forge responses, tokens or anything the worker did not send itself.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("worker follow-up issues are switched off for this repository")]
    Disabled,
    #[error(
        "the repository given with --repo is not one Gitoodo manages with this worker's account; \
         mention the finding in the pull request description"
    )]
    UnknownTarget,
    #[error(
        "the repository given with --repo does not accept follow-up issues from workers; mention \
         the finding in the pull request description"
    )]
    TargetDisabled,
    #[error("the title is empty")]
    EmptyTitle,
    #[error("the title is longer than {MAX_TITLE_CHARS} characters")]
    TitleTooLong,
    #[error("the title must be one line without control characters")]
    TitleControl,
    #[error(
        "the body is too short: describe what is wrong or missing, where, and when it is done \
         (at least {} visible characters)",
        super::intake::MIN_BODY_CHARS
    )]
    BodyTooShort,
    #[error("the body is longer than {MAX_BODY_BYTES} bytes")]
    BodyTooLong,
    #[error(
        "this run already proposed {0} follow-up issue(s), the most allowed; mention further \
         findings in the pull request description"
    )]
    RunCap(u32),
    #[error(
        "too many follow-up issues were opened in this repository during the last hour; mention \
         the finding in the pull request description"
    )]
    RepoCap,
    #[error("an open issue with the same title exists: #{0}; nothing was created")]
    Duplicate(u64),
    #[error(
        "this issue is already a follow-up {MAX_DEPTH} levels deep, the deepest allowed; mention \
         further findings in the pull request description"
    )]
    TooDeep,
    #[error(
        "label {0:?} does not exist in the repository; leave --label out or use one that exists"
    )]
    UnknownLabel(String),
    #[error(
        "label {0:?} is managed by Gitoodo; only a kind label (such as bug or documentation) may be \
         given"
    )]
    ManagedLabel(String),
    #[error("size {0:?} is none of s, m or l; give one of them or leave --size out")]
    Size(String),
    #[error("the repository's labels could not be read; try again without --label")]
    LabelsUnreadable,
    #[error("the forge is rate limiting requests; try again in a few minutes")]
    RateLimited,
    #[error("the forge refused the issue or could not be reached; nothing was created")]
    Forge,
}

impl Refusal {
    /// Stable snake_case name for logs.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::UnknownTarget => "target",
            Self::TargetDisabled => "target_disabled",
            Self::EmptyTitle | Self::TitleTooLong | Self::TitleControl => "title",
            Self::BodyTooShort | Self::BodyTooLong => "body",
            Self::RunCap(_) => "run_cap",
            Self::RepoCap => "repo_cap",
            Self::Duplicate(_) => "duplicate",
            Self::TooDeep => "depth",
            Self::UnknownLabel(_) | Self::ManagedLabel(_) | Self::LabelsUnreadable => "label",
            Self::Size(_) => "size",
            Self::RateLimited => "rate_limited",
            Self::Forge => "forge",
        }
    }

    pub(super) fn from_forge(err: &ForgeError) -> Self {
        if matches!(err, ForgeError::RateLimited { .. }) {
            Self::RateLimited
        } else {
            Self::Forge
        }
    }
}

/// A proposal that passed [`validate`]: trimmed title, body with Gitoodo markers defused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clean {
    pub title: String,
    pub body: String,
    pub kind: Option<String>,
    pub size: Option<Size>,
}

/// Checks size and shape. The body keeps the worker's text, except that HTML comments are
/// defused (`<!--` is written as `&lt;!--`), so a worker cannot plant Gitoodo markers (a fake
/// answer, lease or follow-up origin) in an issue the bot writes.
///
/// # Errors
/// The first [`Refusal`] that applies.
pub fn validate(proposal: &Proposal) -> Result<Clean, Refusal> {
    let title = proposal.title.trim();
    if title.is_empty() {
        return Err(Refusal::EmptyTitle);
    }
    if title.chars().any(char::is_control) {
        return Err(Refusal::TitleControl);
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(Refusal::TitleTooLong);
    }
    if proposal.body.len() > MAX_BODY_BYTES {
        return Err(Refusal::BodyTooLong);
    }
    let body = proposal.body.trim();
    if !super::intake::body_is_complete(body) {
        return Err(Refusal::BodyTooShort);
    }
    let kind = proposal
        .kind
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(|k| {
            if k.chars().count() > MAX_LABEL_CHARS || k.chars().any(char::is_control) {
                Err(Refusal::UnknownLabel(
                    k.chars().take(MAX_LABEL_CHARS).collect(),
                ))
            } else {
                Ok(k.to_owned())
            }
        })
        .transpose()?;
    let size = proposal
        .size
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            parse_size(s).ok_or_else(|| Refusal::Size(s.chars().take(MAX_LABEL_CHARS).collect()))
        })
        .transpose()?;
    Ok(Clean {
        title: title.to_owned(),
        body: body.replace("<!--", "&lt;!--"),
        kind,
        size,
    })
}

/// `s`, `m`, `l` (also `small`, `medium`, `large`, `size:s`), in any case.
fn parse_size(text: &str) -> Option<Size> {
    let lower = text.trim().to_ascii_lowercase();
    let name = lower
        .strip_prefix("size:")
        .or_else(|| lower.strip_prefix("size/"))
        .unwrap_or(&lower);
    match name {
        "s" | "small" => Some(Size::S),
        "m" | "medium" => Some(Size::M),
        "l" | "large" => Some(Size::L),
        _ => None,
    }
}

/// Longest repository name `--repo` accepts.
const MAX_REPO_CHARS: usize = 200;

/// Where a follow-up of a worker in `own` of `account` goes when it names `wanted` with `--repo`
/// (#2683): `None` for its own repository (no `--repo`, or its own name), else the configured
/// name of another repository listed in Gitoodo for the same account (any autopilot state, not
/// switched off) whose `worker_follow_ups` is on. Whether the account still reaches it and the
/// repository is not hidden is checked when the issue is created.
///
/// # Errors
/// [`Refusal::UnknownTarget`] or [`Refusal::TargetDisabled`]; neither echoes the name.
pub fn target(
    config: &Config,
    account: &str,
    own: &str,
    wanted: Option<&str>,
) -> Result<Option<String>, Refusal> {
    let Some(wanted) = wanted.map(str::trim).filter(|w| !w.is_empty()) else {
        return Ok(None);
    };
    let shaped = wanted.chars().count() <= MAX_REPO_CHARS
        && wanted.contains('/')
        && wanted.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        });
    if !shaped {
        return Err(Refusal::UnknownTarget);
    }
    if wanted.eq_ignore_ascii_case(own) {
        return Ok(None);
    }
    let rule = config
        .repos
        .iter()
        .find(|r| {
            r.account_id == account
                && r.full_name.eq_ignore_ascii_case(wanted)
                && r.state != RepoState::Off
        })
        .ok_or(Refusal::UnknownTarget)?;
    if !rule.worker_follow_ups {
        return Err(Refusal::TargetDisabled);
    }
    Ok(Some(rule.full_name.clone()))
}

/// The other repositories a worker in `own` of `account` may name with `--repo` (#2683), sorted:
/// those [`target`] accepts. Hidden or unreachable ones are refused when the issue is created.
#[must_use]
pub fn targets(config: &Config, account: &str, own: &str) -> Vec<String> {
    let mut names: Vec<String> = config
        .repos
        .iter()
        .filter(|r| {
            r.account_id == account
                && !r.full_name.eq_ignore_ascii_case(own)
                && r.state != RepoState::Off
                && r.worker_follow_ups
        })
        .map(|r| r.full_name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The size label of `size` for a worker-written issue (#2534), created in the repository when
/// it has none yet. `None` when the repository's labels could not be read (a second label of the
/// same name must not be made) or the label could not be created: the issue is made without it
/// and triage sizes it later.
pub async fn size_label(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    existing: Result<&[RepoLabel], ()>,
    size: Size,
) -> Option<String> {
    let names: Vec<String> = existing.ok()?.iter().map(|l| l.spec.name.clone()).collect();
    let (name, spec) = crate::triage::plan::size_label(size, &names);
    if let Some(spec) = spec
        && adapter.put_repo_label(repo, None, &spec).await.is_err()
    {
        return None;
    }
    Some(name)
}

/// The title as compared for duplicates: lower case, letters and digits only, single spaces.
#[must_use]
pub fn normalize_title(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A worker id as it may appear in the footer and marker: letters, digits, `.`, `_`, `-`.
pub(super) fn safe_worker(worker: &str) -> String {
    let id: String = worker
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(64)
        .collect();
    if id.is_empty() { "worker".into() } else { id }
}

/// The body of a new follow-up of an ordinary issue (depth 1), see [`issue_body_at`].
#[must_use]
pub fn issue_body(body: &str, origin: Origin<'_>) -> String {
    issue_body_at(body, origin, 1)
}

/// The body of the new issue in the parent's own repository, see [`issue_body_in`].
#[must_use]
pub fn issue_body_at(body: &str, origin: Origin<'_>, depth: u32) -> String {
    issue_body_in(body, origin, None, depth)
}

/// The body of the new issue: the worker's text, the back-reference and the [`MARKER`] with the
/// issue's `depth` in the follow-up chain. `parent_repo` names the parent's repository when the
/// issue goes to another one (#2683): the back-reference reads `owner/repo#n` then, and the
/// marker carries `repo=`.
#[must_use]
pub fn issue_body_in(
    body: &str,
    origin: Origin<'_>,
    parent_repo: Option<&str>,
    depth: u32,
) -> String {
    let worker = safe_worker(origin.worker);
    let parent = origin.parent;
    match parent_repo.map(safe_repo) {
        None => format!(
            "{body}\n\n---\nFollow-up from #{parent} (worker {worker})\n\
             {MARKER} parent={parent} worker={worker} depth={depth} -->\n"
        ),
        Some(repo) => format!(
            "{body}\n\n---\nFollow-up from {repo}#{parent} (worker {worker})\n\
             {MARKER} parent={parent} repo={repo} worker={worker} depth={depth} -->\n"
        ),
    }
}

/// A repository name as it may appear in the back-reference and the marker.
fn safe_repo(repo: &str) -> String {
    repo.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
        .take(MAX_REPO_CHARS)
        .collect()
}

/// The value of `key=` in the [`MARKER`] of `body`.
fn marker_field<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let rest = &body[body.find(MARKER)? + MARKER.len()..];
    rest.split("-->")
        .next()?
        .split_whitespace()
        .find_map(|part| part.strip_prefix(key)?.strip_prefix('='))
}

/// How deep the issue with `body` sits in a follow-up chain: 0 for an ordinary issue, else the
/// `depth` of its [`MARKER`]; a marker written before the depth existed counts as 1.
#[must_use]
pub fn depth_of(body: &str) -> u32 {
    if !body.contains(MARKER) {
        return 0;
    }
    marker_field(body, "depth")
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
}

/// The depth a follow-up of the issue with `parent_body` gets, or [`Refusal::TooDeep`] when the
/// parent already sits at [`MAX_DEPTH`].
///
/// # Errors
/// [`Refusal::TooDeep`].
pub fn child_depth(parent_body: &str) -> Result<u32, Refusal> {
    let depth = depth_of(parent_body);
    if depth >= MAX_DEPTH {
        Err(Refusal::TooDeep)
    } else {
        Ok(depth + 1)
    }
}

/// Whether `body` belongs to a worker follow-up (it carries the [`MARKER`]).
#[must_use]
pub fn is_follow_up(body: &str) -> bool {
    body.contains(MARKER)
}

/// Whether `body` holds text a worker wrote: a follow-up or a part of a split issue (#1012). Such
/// an issue waits for a trusted person's approval although Gitoodo's account opened it, unless the
/// repo plans its workers' issues without asking.
#[must_use]
pub fn is_worker_written(body: &str) -> bool {
    is_follow_up(body) || body.contains(PART_MARKER)
}

/// The parent issue named in the [`MARKER`] of `body`, when it is in the same repository; a
/// follow-up from another repository (#2683) has none here.
#[must_use]
pub fn parent_of(body: &str) -> Option<u64> {
    if marker_field(body, "repo").is_some() {
        return None;
    }
    marker_field(body, "parent").and_then(|n| n.parse().ok())
}

/// The parent named in the [`MARKER`] of `body` as a reference: `#n` in the same repository,
/// `owner/repo#n` in another one (#2683).
#[must_use]
pub fn parent_reference(body: &str) -> Option<String> {
    let parent: u64 = marker_field(body, "parent")?.parse().ok()?;
    Some(marker_field(body, "repo").map_or_else(
        || format!("#{parent}"),
        |repo| format!("{}#{parent}", safe_repo(repo)),
    ))
}

/// The note on the parent issue that lists a created follow-up (`issue`: `#n`, or a link to an
/// issue in another repository, #2683); it names the approval only when the repository the issue
/// went to asks for one (`approval`). In `locale`, the language on the forge (#1890); the title
/// as it is.
#[must_use]
pub fn parent_note(
    locale: Locale,
    issue: &str,
    title: &str,
    worker: &str,
    approval: bool,
) -> String {
    let t = super::note_texts::texts(locale);
    let title = title.replace('`', "'");
    let next = if approval {
        t.follow_up_approval
    } else {
        t.follow_up_queue
    };
    crate::authorship::mark(&super::note_texts::fill(
        t.follow_up,
        &[
            ("issue", issue),
            ("worker", &safe_worker(worker)),
            ("title", &title),
            ("next", next),
        ],
    ))
}

/// Whether `label` (actual name) is one of the labels Gitoodo manages: the catalog of `profile`
/// and the families it writes (`priority:`, `os:`, `host:`, `release:`,
/// `target:`). A worker may not set them.
#[must_use]
pub fn is_managed_label(profile: &Profile, label: &str) -> bool {
    let canonical = profile.canonical(label).to_ascii_lowercase();
    ["priority:", "prio:", "os:", "host:", "release:", "target:"]
        .iter()
        .any(|p| canonical.starts_with(p))
        || profile
            .catalog()
            .iter()
            .any(|spec| spec.name.eq_ignore_ascii_case(label))
}

/// Follow-ups opened per run and per repository; kept by the dispatcher in memory.
#[derive(Debug, Default)]
pub struct Budget {
    runs: BTreeMap<String, u32>,
    repos: BTreeMap<String, VecDeque<i64>>,
}

impl Budget {
    /// Reserves one follow-up for `run` in `repo` at `now` (unix seconds), or says why not.
    /// A reservation that does not end in a created issue is given back with [`Self::release`].
    ///
    /// # Errors
    /// [`Refusal::RunCap`] or [`Refusal::RepoCap`].
    pub fn reserve(&mut self, run: &str, repo: &str, cap: u32, now: i64) -> Result<(), Refusal> {
        let used = self.runs.get(run).copied().unwrap_or(0);
        if used >= cap {
            return Err(Refusal::RunCap(used));
        }
        let times = self.repos.entry(repo.to_owned()).or_default();
        while times.front().is_some_and(|t| now - *t >= 3600) {
            times.pop_front();
        }
        if times.len() >= MAX_PER_REPO_HOUR {
            return Err(Refusal::RepoCap);
        }
        times.push_back(now);
        *self.runs.entry(run.to_owned()).or_default() += 1;
        Ok(())
    }

    /// Gives back a reservation of [`Self::reserve`] (nothing was created).
    pub fn release(&mut self, run: &str, repo: &str, at: i64) {
        if let Some(used) = self.runs.get_mut(run) {
            *used = used.saturating_sub(1);
        }
        if let Some(times) = self.repos.get_mut(repo)
            && let Some(index) = times.iter().rposition(|t| *t == at)
        {
            times.remove(index);
        }
    }

    /// Forgets the runs `keep` does not name (ended runs).
    pub fn retain_runs(&mut self, keep: impl Fn(&str) -> bool) {
        self.runs.retain(|run, _| keep(run));
    }
}

/// The labels of a worker-written issue: the `gitoodo` intake label when the repository has it,
/// and the kind `kind` when it exists there and is no label Gitoodo manages. `existing` are the
/// repository's labels (`Err` when they could not be read).
///
/// # Errors
/// [`Refusal::ManagedLabel`], [`Refusal::UnknownLabel`] or [`Refusal::LabelsUnreadable`].
pub fn labels_for(
    existing: Result<&[RepoLabel], ()>,
    profile: &Profile,
    kind: Option<&str>,
) -> Result<Vec<String>, Refusal> {
    let mut labels = Vec::new();
    let intake = profile.name(GITOODO);
    if let Ok(names) = existing
        && names
            .iter()
            .any(|l| l.spec.name.eq_ignore_ascii_case(intake))
    {
        labels.push(intake.to_owned());
    }
    if let Some(kind) = kind {
        if is_managed_label(profile, kind) || catalog::is_sorted(profile.canonical(kind)) {
            return Err(Refusal::ManagedLabel(kind.to_owned()));
        }
        let names = existing.map_err(|()| Refusal::LabelsUnreadable)?;
        let found = names
            .iter()
            .find(|l| l.spec.name.eq_ignore_ascii_case(kind))
            .ok_or_else(|| Refusal::UnknownLabel(kind.to_owned()))?;
        labels.push(found.spec.name.clone());
    }
    Ok(labels)
}

/// A created follow-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub number: u64,
    pub html_url: String,
    /// The note on the parent issue was posted.
    pub noted: bool,
}

/// Creates the follow-up `clean` of `origin` in `repo`, the parent's own repository; see
/// [`open_in`].
///
/// # Errors
/// [`Refusal`] for a duplicate, a refused label or a forge failure; the forge's own text is
/// never part of it.
pub async fn open(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &Profile,
    clean: &Clean,
    origin: Origin<'_>,
    settings: (bool, &(dyn Fn(&str) -> Locale + Sync)),
) -> Result<Created, Refusal> {
    open_in((adapter, repo), None, profile, (clean, origin), settings).await
}

/// Creates the follow-up `clean` of `origin` in `repo`: refuses a duplicate of an open issue
/// there (by [`normalize_title`]), refuses a parent that already sits at [`MAX_DEPTH`] of a
/// follow-up chain, checks the kind label against `repo`, creates the issue with the `gitoodo`
/// label (when `repo` has it) and the kind, and notes it on the parent issue (`approval`: whether
/// `repo` asks before a worker picks it up). `parent_at` is the parent's repository when it is
/// another one (#2683): the parent is read and noted there, the issue refers to it as
/// `owner/repo#n` and the note links the issue. The issue gets no status label: the intake
/// decides (spec 5.3). The note is in the language on the forge for the parent (#1890): `locale`
/// maps its title and body to it.
///
/// # Errors
/// [`Refusal`] for a duplicate, a refused label or a forge failure; the forge's own text is
/// never part of it.
pub async fn open_in(
    (adapter, repo): (&dyn ForgeAdapter, &Repo),
    parent_at: Option<(&dyn ForgeAdapter, &Repo)>,
    profile: &Profile,
    (clean, origin): (&Clean, Origin<'_>),
    (approval, locale): (bool, &(dyn Fn(&str) -> Locale + Sync)),
) -> Result<Created, Refusal> {
    let query = IssueQuery {
        kind: Some(IssueKind::Issue),
        ..IssueQuery::default()
    };
    let open_issues = adapter
        .list_issues(repo, &query)
        .await
        .map_err(|e| Refusal::from_forge(&e))?;
    let wanted = normalize_title(&clean.title);
    if let Some(same) = open_issues
        .iter()
        .find(|i| i.kind == IssueKind::Issue && normalize_title(&i.title) == wanted)
    {
        return Err(Refusal::Duplicate(same.number));
    }
    let existing = adapter.repo_labels(repo).await;
    let mut labels = labels_for(
        existing.as_deref().map_err(|_| ()),
        profile,
        clean.kind.as_deref(),
    )?;
    if let Some(size) = clean.size
        && let Some(label) =
            size_label(adapter, repo, existing.as_deref().map_err(|_| ()), size).await
    {
        labels.push(label);
    }
    // The worker's own issue is open while it works; one that is not listed is read directly.
    let listed = open_issues
        .iter()
        .find(|i| parent_at.is_none() && i.kind == IssueKind::Issue && i.number == origin.parent);
    let (parent_adapter, parent_repo) = parent_at.unwrap_or((adapter, repo));
    let (parent_title, parent_body) = match listed {
        Some(parent) => (parent.title.clone(), parent.body.clone()),
        None => {
            let parent = parent_adapter
                .get_issue(parent_repo, origin.parent, IssueKind::Issue)
                .await
                .map_err(|e| Refusal::from_forge(&e))?;
            (parent.title, parent.body)
        }
    };
    let depth = child_depth(&parent_body)?;
    let elsewhere = parent_at.map(|(_, parent)| parent.full_name.as_str());
    let new = NewIssue {
        title: clean.title.clone(),
        body: issue_body_in(&clean.body, origin, elsewhere, depth),
        labels,
        assignees: Vec::new(),
    };
    let issue = adapter
        .create_issue(repo, &new)
        .await
        .map_err(|e| Refusal::from_forge(&e))?;
    let reference = if elsewhere.is_some() {
        issue_link(&repo.full_name, issue.number, &issue.html_url)
    } else {
        format!("#{}", issue.number)
    };
    let language = locale(&format!("{parent_title}\n\n{parent_body}"));
    let note = parent_note(language, &reference, &clean.title, origin.worker, approval);
    let noted = parent_adapter
        .post_comment(parent_repo, origin.parent, IssueKind::Issue, &note)
        .await
        .is_ok();
    Ok(Created {
        number: issue.number,
        html_url: issue.html_url,
        noted,
    })
}

/// An issue of another repository as the parent's note names it (#2683): `owner/repo#n`, linked
/// to its page when the forge gave a web address.
fn issue_link(repo: &str, number: u64, html_url: &str) -> String {
    let name = format!("{}#{number}", safe_repo(repo));
    let url_ok = (html_url.starts_with("https://") || html_url.starts_with("http://"))
        && !html_url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '(' | ')' | '<' | '>'));
    if url_ok {
        format!("[{name}]({html_url})")
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "The cache in src/list.rs never expires; add a TTL and a test.";

    fn proposal(title: &str, body: &str, kind: Option<&str>) -> Proposal {
        Proposal {
            title: title.into(),
            body: body.into(),
            kind: kind.map(str::to_owned),
            size: None,
        }
    }

    #[test]
    fn a_worker_size_is_read_in_any_usual_spelling_and_a_wrong_one_refused() {
        let sized = |size: &str| {
            validate(&Proposal {
                size: Some(size.into()),
                ..proposal("Cache never expires", BODY, None)
            })
        };
        assert_eq!(sized("s").unwrap().size, Some(Size::S));
        assert_eq!(sized(" Medium ").unwrap().size, Some(Size::M));
        assert_eq!(sized("size:L").unwrap().size, Some(Size::L));
        assert_eq!(sized("").unwrap().size, None);
        assert_eq!(sized("xl"), Err(Refusal::Size("xl".into())));
        assert_eq!(Refusal::Size("xl".into()).code(), "size");
    }

    #[test]
    fn validation_bounds_title_body_and_label() {
        assert_eq!(
            validate(&proposal("  ", BODY, None)),
            Err(Refusal::EmptyTitle)
        );
        assert_eq!(
            validate(&proposal("a\nb", BODY, None)),
            Err(Refusal::TitleControl)
        );
        assert_eq!(
            validate(&proposal(&"t".repeat(MAX_TITLE_CHARS + 1), BODY, None)),
            Err(Refusal::TitleTooLong)
        );
        assert_eq!(
            validate(&proposal("T", "too short", None)),
            Err(Refusal::BodyTooShort)
        );
        assert_eq!(
            validate(&proposal("T", &"x".repeat(MAX_BODY_BYTES + 1), None)),
            Err(Refusal::BodyTooLong)
        );
        let clean = validate(&proposal(
            " Cache never expires ",
            &format!("{BODY}\n<!-- gitoodo:answer v2 id=\"q1\" -->"),
            Some(" bug "),
        ))
        .unwrap();
        assert_eq!(clean.title, "Cache never expires");
        assert_eq!(clean.kind.as_deref(), Some("bug"));
        assert!(!clean.body.contains("<!--"), "markers are defused");
        assert!(
            validate(&proposal("T", BODY, Some("")))
                .unwrap()
                .kind
                .is_none()
        );
    }

    #[test]
    fn titles_compare_without_case_punctuation_or_spacing() {
        assert_eq!(
            normalize_title("Fix:  the Cache, please!"),
            normalize_title("fix the cache please")
        );
        assert_ne!(normalize_title("Fix cache"), normalize_title("Fix caches"));
    }

    #[test]
    fn body_carries_back_reference_and_marker() {
        let body = issue_body(
            BODY,
            Origin {
                parent: 42,
                worker: "w-1 `x`",
            },
        );
        assert!(body.starts_with(BODY));
        assert!(body.contains("Follow-up from #42 (worker w-1x)"));
        assert!(is_follow_up(&body));
        assert_eq!(parent_of(&body), Some(42));
        assert!(!is_follow_up(BODY));
        assert_eq!(parent_of(BODY), None);
        assert_eq!(depth_of(&body), 1);
        assert_eq!(depth_of(BODY), 0);
    }

    /// #2683: `--repo` takes only another repository listed in Gitoodo for the same account
    /// (any autopilot state) whose worker follow-ups are on; the worker's own name means its own
    /// repository, and a refusal never echoes the name.
    #[test]
    fn a_follow_up_goes_only_to_a_listed_repository_of_the_same_account() {
        use crate::orchestration::config::RepoConfig;
        let mut config = Config::default();
        for (account, name, state) in [
            ("a", "o/paused", RepoState::Paused),
            ("a", "o/active", RepoState::Active),
            ("a", "o/observed", RepoState::Observed),
            ("a", "o/off", RepoState::Off),
            ("b", "o/other-account", RepoState::Active),
        ] {
            let mut rule = RepoConfig::observed(account, name);
            rule.state = state;
            config.repos.push(rule);
        }
        let to = |wanted: Option<&str>| target(&config, "a", "o/r", wanted);
        assert_eq!(to(None), Ok(None));
        assert_eq!(to(Some(" ")), Ok(None));
        assert_eq!(to(Some("o/r")), Ok(None), "its own repository");
        assert_eq!(to(Some("O/R")), Ok(None));
        for listed in ["o/paused", "o/active", "o/observed"] {
            assert_eq!(to(Some(listed)), Ok(Some(listed.to_owned())), "{listed}");
        }
        assert_eq!(to(Some("O/Active")), Ok(Some("o/active".to_owned())));
        for refused in [
            "o/unlisted",
            "o/off",
            "o/other-account",
            "no-slash",
            "o/../r",
            "o//r",
            "https://forge.example/o/active",
            "o/r x",
        ] {
            assert_eq!(to(Some(refused)), Err(Refusal::UnknownTarget), "{refused}");
        }
        assert_eq!(
            targets(&config, "a", "o/r"),
            ["o/active", "o/observed", "o/paused"]
        );
        config.set_worker_follow_ups("a", "o/paused", false);
        assert_eq!(targets(&config, "a", "o/r"), ["o/active", "o/observed"]);
        assert_eq!(
            target(&config, "a", "o/r", Some("o/paused")),
            Err(Refusal::TargetDisabled)
        );
        assert!(!Refusal::UnknownTarget.to_string().contains("o/"));
        assert_eq!(Refusal::UnknownTarget.code(), "target");
        assert_eq!(Refusal::TargetDisabled.code(), "target_disabled");
    }

    /// #2683: a follow-up in another repository names its parent as `owner/repo#n`; it has no
    /// parent in its own repository, and its depth counts on.
    #[test]
    fn a_follow_up_from_another_repository_refers_to_it() {
        let origin = Origin {
            parent: 42,
            worker: "w-1",
        };
        let body = issue_body_in(BODY, origin, Some("o/app"), 2);
        assert!(
            body.contains("Follow-up from o/app#42 (worker w-1)"),
            "{body}"
        );
        assert!(is_follow_up(&body));
        assert_eq!(
            parent_of(&body),
            None,
            "the parent is not in this repository"
        );
        assert_eq!(parent_reference(&body).as_deref(), Some("o/app#42"));
        assert_eq!(depth_of(&body), 2);
        let here = issue_body(BODY, origin);
        assert_eq!(parent_reference(&here).as_deref(), Some("#42"));
        assert_eq!(parent_of(&here), Some(42));
        assert_eq!(
            issue_link("o/app", 5, "https://forge.example/o/app/issues/5"),
            "[o/app#5](https://forge.example/o/app/issues/5)"
        );
        assert_eq!(issue_link("o/app", 5, ""), "o/app#5");
        assert_eq!(issue_link("o/app", 5, "javascript:x"), "o/app#5");
        let note = parent_note(Locale::En, "[o/app#5](u)", "T", "w", false);
        assert!(note.contains("Follow-up issue [o/app#5](u)"), "{note}");
    }

    /// Follow-ups of follow-ups stop at [`MAX_DEPTH`]; a marker from before the depth counts as 1.
    #[test]
    fn follow_up_chains_stop_at_the_deepest_level() {
        let origin = Origin {
            parent: 7,
            worker: "w",
        };
        assert_eq!(child_depth(BODY), Ok(1));
        let mut body = BODY.to_owned();
        for level in 1..=MAX_DEPTH {
            let depth = child_depth(&body).unwrap();
            assert_eq!(depth, level);
            body = issue_body_at(BODY, origin, depth);
            assert_eq!(depth_of(&body), level);
            assert_eq!(parent_of(&body), Some(7));
        }
        assert_eq!(child_depth(&body), Err(Refusal::TooDeep));
        assert_eq!(Refusal::TooDeep.code(), "depth");
        let legacy = format!("{BODY}\n{MARKER} parent=7 worker=w -->\n");
        assert_eq!(depth_of(&legacy), 1);
        assert!(
            parent_note(Locale::En, "#9", "T", "w", true).contains("approval"),
            "the note names the approval only when the repo asks"
        );
        assert!(!parent_note(Locale::En, "#9", "T", "w", false).contains("approval"));
    }

    #[test]
    fn budget_caps_runs_and_repositories_and_gives_back_failures() {
        let mut budget = Budget::default();
        for _ in 0..3 {
            budget.reserve("run-1", "o/r", 3, 100).unwrap();
        }
        assert_eq!(
            budget.reserve("run-1", "o/r", 3, 100),
            Err(Refusal::RunCap(3))
        );
        budget.release("run-1", "o/r", 100);
        budget.reserve("run-1", "o/r", 3, 101).unwrap();
        assert_eq!(
            budget.reserve("run-2", "o/r", 0, 100),
            Err(Refusal::RunCap(0))
        );
        // Ten per repository and hour over all runs.
        for run in 0..7 {
            budget
                .reserve(&format!("other-{run}"), "o/r", 3, 200)
                .unwrap();
        }
        assert_eq!(budget.reserve("late", "o/r", 3, 300), Err(Refusal::RepoCap));
        // The hourly budget is per repository the issues go to (#2683): a full one does not
        // stop follow-ups into another.
        assert!(budget.reserve("late", "o/other", 3, 300).is_ok());
        assert!(budget.reserve("late", "o/r", 3, 100 + 3600).is_ok());
        budget.retain_runs(|run| run != "run-1");
        assert!(budget.reserve("run-1", "x/y", 3, 0).is_ok());
    }

    #[test]
    fn managed_labels_are_refused_kind_labels_pass() {
        let profile = Profile::default();
        for label in [
            "ready",
            "needs-human",
            "priority:p0",
            "release:next",
            "host:mac",
            "target:main",
            "gitoodo",
        ] {
            assert!(is_managed_label(&profile, label), "{label}");
        }
        for label in ["bug", "documentation", "enhancement"] {
            assert!(!is_managed_label(&profile, label), "{label}");
        }
    }

    #[test]
    fn refusals_name_no_forge_text() {
        let err = ForgeError::Rejected {
            status: 422,
            message: "secret-ish server text".into(),
        };
        let refusal = Refusal::from_forge(&err);
        assert!(!refusal.to_string().contains("secret-ish"));
        assert_eq!(
            Refusal::from_forge(&ForgeError::RateLimited { retry_after: None }),
            Refusal::RateLimited
        );
    }
}
