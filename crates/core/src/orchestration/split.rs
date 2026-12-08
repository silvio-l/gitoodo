//! Splitting an issue that is too big for one run into parts (#1012). A worker first sizes up its
//! issue; when one coherent run cannot implement and verify it, it sends a plan
//! (`gitoodo worker split --plan <file>`) before writing code. The dispatcher checks the plan and
//! opens each part as an issue with the connected account: goal, scope and acceptance criteria
//! from the worker, a `Depends on` line for the parts it needs (the dependency syntax of
//! [`super::dependencies`]) and the [`PART_MARKER`] naming the parent and the part's index.
//! Each part goes into the parent's release (milestone and `release:next`, #2061); an open part
//! is a dependency of its parent in the release graph too ([`open_parts_by`]).
//!
//! The parent waits while one of its parts is open ([`open_parts`], shared by the read model, the
//! classifier and the hygiene pass) and is then an umbrella issue ([`super::umbrella`], #1816):
//! its next worker checks it against what the parts delivered and closes it, finishes a small
//! remainder or waits for follow-ups, instead of implementing it again.
//! A part is worker-written text like a follow-up: the intake asks for approval unless the repo
//! plans its workers' issues without asking (`docs/security.md`). A part is never split again,
//! and a split that is run again reuses the parts that exist (by index) instead of duplicating
//! them. Plan checks and texts are pure; [`open`] holds the forge effects.

use super::config::Profile;
use super::follow_up::{self, Clean, Origin, PART_MARKER, Proposal};
use super::note_texts;
use crate::forge::maintenance::RepoLabel;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{Issue, IssueKind, NewIssue, Repo};
use crate::triage::output::Size;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

/// Most parts one plan may have.
pub const MAX_PARTS: usize = 8;
/// Largest plan file, in bytes; it travels in one request to the dispatcher.
pub const MAX_PLAN_BYTES: usize = 32 * 1024;
/// Longest reason, in characters.
pub const MAX_REASON_CHARS: usize = 500;
/// Splits per repository and hour over all workers: a ceiling against runaway runs.
pub const MAX_PER_REPO_HOUR: usize = 5;

/// A worker's plan as it sends it
/// (`{"reason": …, "parts": [{"title", "body", "label", "size", "after"}]}`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    #[serde(default)]
    pub reason: String,
    pub parts: Vec<PlanPart>,
}

/// One part of a [`Plan`]: an issue of its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanPart {
    pub title: String,
    /// Goal, scope and acceptance criteria.
    pub body: String,
    /// One kind label that exists in the repository (`bug`, `documentation` …).
    #[serde(default)]
    pub label: Option<String>,
    /// The worker's estimate of the part, `s`, `m` or `l` (#2534): the part gets its size label
    /// at once, so the worker model table applies without triage.
    #[serde(default)]
    pub size: Option<String>,
    /// Indices (0-based) of earlier parts this one needs first.
    #[serde(default)]
    pub after: Vec<usize>,
}

/// Why a split was refused. The texts go to the worker as they are: they never carry forge
/// responses, tokens or anything the worker did not send itself.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error(
        "splitting is switched off for this repository (worker follow-up issues are off); do the \
         whole issue in this run"
    )]
    Disabled,
    #[error(
        "the plan is not valid: it must be JSON like {{\"reason\": \"…\", \"parts\": [{{\"title\": \
         \"…\", \"body\": \"…\", \"label\": \"optional kind\", \"size\": \"s|m|l\", \"after\": [0]}}]}} \
         with no other fields"
    )]
    Unreadable,
    #[error("the plan is larger than {MAX_PLAN_BYTES} bytes; keep the part descriptions short")]
    TooLarge,
    #[error(
        "the plan needs at least two parts; an issue that fits into one part is done in this run"
    )]
    TooFew,
    #[error("the plan has more than {MAX_PARTS} parts; split into fewer, larger parts")]
    TooMany,
    #[error(
        "the reason is missing or longer than {MAX_REASON_CHARS} characters; say in a sentence \
         why one run is not enough"
    )]
    Reason,
    #[error(
        "parts[{part}] names {after} in `after`; only earlier parts may be named (0-based indices)"
    )]
    After { part: usize, after: usize },
    #[error("parts[{index}]: {refusal}")]
    Part {
        index: usize,
        refusal: follow_up::Refusal,
    },
    #[error("parts[{first}] and parts[{second}] have the same title")]
    SameTitle { first: usize, second: usize },
    #[error(
        "parts[{0}] depends on the issue being split; a part never waits for its parent (the \
         parent waits for its parts)"
    )]
    ParentDependency(usize),
    #[error(
        "this issue is itself a part of #{0}; a part is never split again. Do all of it in this run"
    )]
    IsPart(u64),
    #[error(
        "the parts of this issue are all closed; check them against this issue in this run \
         instead of splitting again"
    )]
    PartsDone,
    #[error(
        "too many issues were split in this repository during the last hour; do the issue in this \
         run or ask with `gitoodo ask`"
    )]
    RepoCap,
    #[error("the forge is rate limiting requests; try again in a few minutes")]
    RateLimited,
    #[error("the forge refused the parts or could not be reached; nothing was created")]
    Forge,
    #[error(
        "the forge refused parts[{index}] or could not be reached; {} were created and are \
         reused when you run the same split again",
        numbers(.created)
    )]
    Partial { index: usize, created: Vec<u64> },
}

impl Refusal {
    /// Stable snake_case name for logs.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Unreadable | Self::TooLarge => "plan",
            Self::TooFew | Self::TooMany => "part_count",
            Self::Reason => "reason",
            Self::After { .. } | Self::ParentDependency(_) => "order",
            Self::Part { .. } | Self::SameTitle { .. } => "part",
            Self::IsPart(_) => "is_part",
            Self::PartsDone => "parts_done",
            Self::RepoCap => "repo_cap",
            Self::RateLimited => "rate_limited",
            Self::Forge => "forge",
            Self::Partial { .. } => "partial",
        }
    }

    fn from_forge(err: &ForgeError) -> Self {
        if matches!(err, ForgeError::RateLimited { .. }) {
            Self::RateLimited
        } else {
            Self::Forge
        }
    }
}

/// `#1, #2` for texts.
fn numbers(list: &[u64]) -> String {
    list.iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A part that passed [`validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanPart {
    pub clean: Clean,
    pub after: Vec<usize>,
}

/// A plan that passed [`validate`]: one-line reason without markers, checked parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanPlan {
    pub reason: String,
    pub parts: Vec<CleanPart>,
}

/// Reads a plan file's text.
///
/// # Errors
/// [`Refusal::TooLarge`] or [`Refusal::Unreadable`] (the parser's text is not echoed).
pub fn parse(text: &str) -> Result<Plan, Refusal> {
    if text.len() > MAX_PLAN_BYTES {
        return Err(Refusal::TooLarge);
    }
    serde_json::from_str(text).map_err(|_| Refusal::Unreadable)
}

/// Checks a plan: 2 to [`MAX_PARTS`] parts, a reason, each part by the follow-up rules
/// ([`follow_up::validate`], which defuses Gitoodo markers in the text), `after` naming only
/// earlier parts and no two parts with the same title.
///
/// # Errors
/// The first [`Refusal`] that applies.
pub fn validate(plan: &Plan) -> Result<CleanPlan, Refusal> {
    if plan.parts.len() < 2 {
        return Err(Refusal::TooFew);
    }
    if plan.parts.len() > MAX_PARTS {
        return Err(Refusal::TooMany);
    }
    let reason = plan.reason.split_whitespace().collect::<Vec<_>>().join(" ");
    if reason.is_empty() || reason.chars().count() > MAX_REASON_CHARS {
        return Err(Refusal::Reason);
    }
    let mut parts: Vec<CleanPart> = Vec::with_capacity(plan.parts.len());
    for (index, part) in plan.parts.iter().enumerate() {
        let clean = follow_up::validate(&Proposal {
            title: part.title.clone(),
            body: part.body.clone(),
            kind: part.label.clone(),
            size: part.size.clone(),
        })
        .map_err(|refusal| Refusal::Part { index, refusal })?;
        if let Some(&after) = part.after.iter().find(|a| **a >= index) {
            return Err(Refusal::After { part: index, after });
        }
        let title = follow_up::normalize_title(&clean.title);
        if let Some(first) = parts
            .iter()
            .position(|p| follow_up::normalize_title(&p.clean.title) == title)
        {
            return Err(Refusal::SameTitle {
                first,
                second: index,
            });
        }
        let mut after = part.after.clone();
        after.sort_unstable();
        after.dedup();
        parts.push(CleanPart { clean, after });
    }
    Ok(CleanPlan {
        reason: reason.replace("<!--", "&lt;!--").replace('`', "'"),
        parts,
    })
}

/// Where a part belongs: its parent issue and its index in the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartOf {
    pub parent: u64,
    pub index: usize,
}

/// The parent and index named in the [`PART_MARKER`] of `body`, if it carries one.
#[must_use]
pub fn part_of(body: &str) -> Option<PartOf> {
    let rest = &body[body.find(PART_MARKER)? + PART_MARKER.len()..];
    let rest = rest.split("-->").next()?;
    let field = |name: &str| {
        rest.split_whitespace()
            .find_map(|f| f.strip_prefix(name))
            .and_then(|n| n.parse::<u64>().ok())
    };
    Some(PartOf {
        parent: field("parent=")?,
        index: usize::try_from(field("index=")?).ok()?,
    })
}

/// The body of part `index` of `count`: the worker's text, a `Depends on` line for the parts it
/// needs (`deps`, issue numbers), the back-reference and the [`PART_MARKER`].
#[must_use]
pub fn part_body(
    body: &str,
    origin: Origin<'_>,
    index: usize,
    count: usize,
    deps: &[u64],
) -> String {
    let worker = follow_up::safe_worker(origin.worker);
    let mut text = body.trim_end().to_owned();
    if !deps.is_empty() {
        let list = deps
            .iter()
            .map(|n| format!("#{n}"))
            .collect::<Vec<_>>()
            .join(" and ");
        write!(text, "\n\nDepends on {list}").ok();
    }
    write!(
        text,
        "\n\n---\nPart {} of {count} of #{parent} (split by worker {worker})\n\
         {PART_MARKER} parent={parent} index={index} worker={worker} -->\n",
        index + 1,
        parent = origin.parent,
    )
    .ok();
    text
}

/// The parts of `parent` among `issues` by index: issues carrying a [`PART_MARKER`] that names
/// it, written by an account `ours` accepts (Gitoodo's own: nobody else's issue can claim to be a
/// part). The lowest number wins when an index appears twice.
pub fn parts_of<'a>(
    issues: impl IntoIterator<Item = &'a Issue>,
    parent: u64,
    ours: &dyn Fn(&str) -> bool,
) -> BTreeMap<usize, &'a Issue> {
    let mut found: BTreeMap<usize, &Issue> = BTreeMap::new();
    for issue in issues {
        if issue.kind != IssueKind::Issue || !ours(&issue.author) {
            continue;
        }
        let Some(of) = part_of(&issue.body).filter(|p| p.parent == parent) else {
            continue;
        };
        found
            .entry(of.index)
            .and_modify(|seen| {
                if issue.number < seen.number {
                    *seen = issue;
                }
            })
            .or_insert(issue);
    }
    found
}

/// The open parts of every parent among `issues`, by parent number: what the parent waits for.
/// Only issues of an account `ours` accepts count (see [`parts_of`]).
pub fn open_parts<'a>(
    issues: impl IntoIterator<Item = &'a Issue>,
    ours: &dyn Fn(&str) -> bool,
) -> BTreeMap<u64, BTreeSet<u64>> {
    let mut out: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    for issue in issues {
        if !issue.open || issue.kind != IssueKind::Issue || !ours(&issue.author) {
            continue;
        }
        if let Some(of) = part_of(&issue.body)
            && of.parent != issue.number
        {
            out.entry(of.parent).or_default().insert(issue.number);
        }
    }
    out
}

/// [`open_parts`] of `issues` as the account of `adapter` or one of `writers` (the logins Gitoodo
/// wrote with, also earlier ones) opened them: what the release focus and the release pull need
/// to see as dependencies (#2061). The login is asked only when a part is open; when it cannot
/// be read, `writers` alone count.
pub async fn open_parts_by(
    adapter: &dyn ForgeAdapter,
    issues: &[crate::forge::maintenance::ManagedIssue],
    writers: &[String],
) -> BTreeMap<u64, BTreeSet<u64>> {
    if !any_part(issues.iter().map(|i| &i.issue)) {
        return BTreeMap::new();
    }
    let me = adapter
        .current_user()
        .await
        .map(|u| u.login)
        .unwrap_or_default();
    open_parts(issues.iter().map(|i| &i.issue), &|login| {
        (!me.is_empty() && login.eq_ignore_ascii_case(&me))
            || writers.iter().any(|w| w.eq_ignore_ascii_case(login))
    })
}

/// Whether any of `issues` carries a [`PART_MARKER`]: only then is it worth asking who Gitoodo's
/// account is.
pub fn any_part<'a>(issues: impl IntoIterator<Item = &'a Issue>) -> bool {
    issues
        .into_iter()
        .any(|i| i.open && i.body.contains(PART_MARKER))
}

/// Start of the marker of the note on the parent that lists its parts.
pub const NOTE_MARKER: &str = "<!-- gitoodo:split";

/// One part as the parent's note and the brief name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartState {
    pub number: u64,
    pub title: String,
    pub open: bool,
}

fn quoted_title(title: &str) -> String {
    format!("`{}`", title.replace('`', "'"))
}

/// The note on the parent issue that lists its parts and says that it waits for them, in
/// `locale`, the language on the forge (#1890); the worker's reason and the part titles as they
/// are.
#[must_use]
pub fn parent_note(
    locale: Locale,
    parent: u64,
    parts: &[(PartState, Vec<u64>)],
    reason: &str,
    worker: &str,
) -> String {
    let t = note_texts::texts(locale);
    let mut text = note_texts::fill(
        t.split,
        &[
            ("worker", &follow_up::safe_worker(worker)),
            ("count", &parts.len().to_string()),
            ("reason", reason),
        ],
    );
    text.push('\n');
    for (part, deps) in parts {
        write!(text, "\n- #{} {}", part.number, quoted_title(&part.title)).ok();
        if !deps.is_empty() {
            text.push_str(&note_texts::fill(
                t.split_after,
                &[("list", &numbers(deps))],
            ));
        }
    }
    write!(
        text,
        "\n\n{}\n{NOTE_MARKER} parent={parent} -->",
        t.split_waits
    )
    .ok();
    crate::authorship::mark(&text)
}

/// Maps an issue's title and body to the language on the forge for it (#980, #1890).
pub type IssueLocale<'a> = dyn Fn(&str) -> Locale + Sync + 'a;

/// The result of [`open`]: every part of the plan with its number, new or reused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    pub parts: Vec<PartState>,
    /// How many of them this call created (0: all existed already).
    pub created: usize,
    /// The note on the parent issue is there (posted now or earlier).
    pub noted: bool,
}

/// The logins Gitoodo wrote with before the current one (`orchestrator_writers`, #764): parts
/// they opened still count as Gitoodo's own after the forge account was switched.
#[must_use]
pub fn earlier_writers(config: &super::config::Config) -> Vec<String> {
    config
        .orchestrator_writers
        .values()
        .flatten()
        .cloned()
        .collect()
}

/// Whether `login` is Gitoodo's own: the login it writes with now (`me`) or an earlier one.
#[must_use]
pub fn is_ours(login: &str, me: &str, earlier: &[String]) -> bool {
    login.eq_ignore_ascii_case(me) || earlier.iter().any(|w| w.eq_ignore_ascii_case(login))
}

/// Adds each part's size label (#2534) once the plan passed every check; the first part that needs a missing one creates it, the
/// others reuse its name. A label that cannot be created is left out: triage sizes the part.
async fn add_sizes(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    repo_labels: Option<&Result<Vec<RepoLabel>, ForgeError>>,
    sizes: &[(usize, Size)],
    labels: &mut [Vec<String>],
) {
    let held = repo_labels.map_or(Err(()), |r| r.as_deref().map_err(|_| ()));
    let mut names: BTreeMap<&'static str, Option<String>> = BTreeMap::new();
    for (index, size) in sizes {
        let name = match names.get(size.code()) {
            Some(name) => name.clone(),
            None => {
                let name = follow_up::size_label(adapter, repo, held, *size).await;
                names.insert(size.code(), name.clone());
                name
            }
        };
        if let Some(name) = name {
            labels[*index].push(name);
        }
    }
}

/// The target branch labels of the parent: a part of a hotfix goes where it goes (#2762).
fn target_labels(issues: &[&Issue], parent: u64) -> Vec<String> {
    issues
        .iter()
        .filter(|i| i.number == parent && i.kind == IssueKind::Issue)
        .flat_map(|i| &i.labels)
        .filter(|l| crate::repo_branches::is_target_label(l))
        .cloned()
        .collect()
}

/// Adds the labels a part takes over from its parent that it does not carry yet.
fn inherit(own: &mut Vec<String>, inherited: &[String]) {
    for label in inherited {
        if !own.iter().any(|l| l.eq_ignore_ascii_case(label)) {
            own.push(label.clone());
        }
    }
}

/// Opens the parts of `plan` for the parent `origin.parent` in `repo`. Parts that exist already
/// (by index, open or closed, written by this account or an `earlier` one) are reused, so a split run again after a
/// restart creates only the missing ones. Refused: a parent that is itself a part, a parent whose
/// parts are all closed, a part that depends on the parent, a duplicate of another open issue's
/// title and a label the repository does not have; all of these before anything is created. Each
/// part gets the `gitoodo` label (when the repository has it) and its kind, never a status: the
/// intake decides (spec 5.3). The note on the parent is in the language on the forge for it
/// (#1890): `locale` maps its title and body to it.
///
/// # Errors
/// A [`Refusal`]; a forge failure after some parts were created is [`Refusal::Partial`]. The
/// forge's own text is never part of it.
pub async fn open(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &Profile,
    plan: &CleanPlan,
    origin: Origin<'_>,
    (earlier, locale): (&[String], &IssueLocale<'_>),
) -> Result<Split, Refusal> {
    let me = adapter
        .current_user()
        .await
        .map_err(|e| Refusal::from_forge(&e))?
        .login;
    let ours = |login: &str| is_ours(login, &me, earlier);
    let managed = adapter
        .managed_issues(repo)
        .await
        .map_err(|e| Refusal::from_forge(&e))?;
    let issues: Vec<&Issue> = managed.iter().map(|m| &m.issue).collect();
    if let Some(of) = issues
        .iter()
        .find(|i| i.number == origin.parent && i.kind == IssueKind::Issue)
        .and_then(|i| part_of(&i.body))
    {
        return Err(Refusal::IsPart(of.parent));
    }
    let language = locale(
        &issues
            .iter()
            .find(|i| i.number == origin.parent && i.kind == IssueKind::Issue)
            .map(|i| format!("{}\n\n{}", i.title, i.body))
            .unwrap_or_default(),
    );
    let (release_milestone, release_label) = parent_release(&managed, origin.parent, profile);
    let mut inherited = target_labels(&issues, origin.parent);
    inherited.extend(release_label);
    let existing = parts_of(issues.iter().copied(), origin.parent, &ours);
    if !existing.is_empty() && existing.values().all(|i| !i.open) {
        return Err(Refusal::PartsDone);
    }
    let parent_key = (repo.full_name.clone(), origin.parent);
    let mut labels = Vec::with_capacity(plan.parts.len());
    let missing = (0..plan.parts.len()).any(|i| !existing.contains_key(&i));
    let repo_labels = if missing {
        Some(adapter.repo_labels(repo).await)
    } else {
        None
    };
    let reused: BTreeSet<u64> = existing.values().map(|i| i.number).collect();
    let mut sizes = Vec::new();
    for (index, part) in plan.parts.iter().enumerate() {
        if super::dependencies::references(&part.clean.body, repo).contains(&parent_key) {
            return Err(Refusal::ParentDependency(index));
        }
        if existing.contains_key(&index) {
            labels.push(Vec::new());
            continue;
        }
        let wanted = follow_up::normalize_title(&part.clean.title);
        if let Some(same) = issues.iter().find(|i| {
            i.open
                && i.kind == IssueKind::Issue
                && !reused.contains(&i.number)
                && follow_up::normalize_title(&i.title) == wanted
        }) {
            return Err(Refusal::Part {
                index,
                refusal: follow_up::Refusal::Duplicate(same.number),
            });
        }
        let held = repo_labels
            .as_ref()
            .map_or(Err(()), |r| r.as_deref().map_err(|_| ()));
        let mut own = follow_up::labels_for(held, profile, part.clean.kind.as_deref())
            .map_err(|refusal| Refusal::Part { index, refusal })?;
        inherit(&mut own, &inherited);
        sizes.extend(part.clean.size.map(|size| (index, size)));
        labels.push(own);
    }
    add_sizes(adapter, repo, repo_labels.as_ref(), &sizes, &mut labels).await;
    let mut states: Vec<(PartState, Vec<u64>)> = Vec::with_capacity(plan.parts.len());
    let mut created = Vec::new();
    for (index, (part, labels)) in plan.parts.iter().zip(labels).enumerate() {
        let deps: Vec<u64> = part.after.iter().map(|a| states[*a].0.number).collect();
        if let Some(issue) = existing.get(&index) {
            states.push((
                PartState {
                    number: issue.number,
                    title: issue.title.clone(),
                    open: issue.open,
                },
                deps,
            ));
            continue;
        }
        let new = NewIssue {
            title: part.clean.title.clone(),
            body: part_body(&part.clean.body, origin, index, plan.parts.len(), &deps),
            labels,
            assignees: Vec::new(),
        };
        let issue = adapter.create_issue(repo, &new).await.map_err(|e| {
            if created.is_empty() {
                Refusal::from_forge(&e)
            } else {
                Refusal::Partial {
                    index,
                    created: created.clone(),
                }
            }
        })?;
        created.push(issue.number);
        if let Some(milestone) = release_milestone {
            into_milestone(adapter, repo, (issue.number, origin.parent), milestone).await;
        }
        states.push((
            PartState {
                number: issue.number,
                title: part.clean.title.clone(),
                open: true,
            },
            deps,
        ));
    }
    // The note goes on once: with the parts created now, or when an earlier run created them all
    // but stopped before its note.
    let posted_before = created.is_empty()
        && adapter
            .list_comments(repo, origin.parent, IssueKind::Issue)
            .await
            .is_ok_and(|comments| {
                comments
                    .iter()
                    .any(|c| ours(&c.author) && c.body.contains(NOTE_MARKER))
            });
    let noted = posted_before
        || adapter
            .post_comment(
                repo,
                origin.parent,
                IssueKind::Issue,
                &parent_note(
                    language,
                    origin.parent,
                    &states,
                    &plan.reason,
                    origin.worker,
                ),
            )
            .await
            .is_ok();
    Ok(Split {
        parts: states.into_iter().map(|(state, _)| state).collect(),
        created: created.len(),
        noted,
    })
}

/// The release of the split issue `parent` its parts go into (#2061), so a release never waits
/// for a part outside it: its milestone, and its `release:next` label (the name it carries).
fn parent_release(
    managed: &[crate::forge::maintenance::ManagedIssue],
    parent: u64,
    profile: &Profile,
) -> (Option<u64>, Option<String>) {
    let Some(item) = managed
        .iter()
        .find(|m| m.issue.number == parent && m.issue.kind == IssueKind::Issue)
    else {
        return (None, None);
    };
    let label = item
        .issue
        .labels
        .iter()
        .find(|l| super::release::is_next_label(profile.canonical(l)))
        .cloned();
    (item.milestone, label)
}

/// Puts the new part `number` of `parent` into the parent's `milestone`. A failure only logs:
/// the hygiene's release pass puts it there on its next run, as an open part is a dependency of
/// its parent there too (#2061).
async fn into_milestone(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    (number, parent): (u64, u64),
    milestone: u64,
) {
    if let Err(err) = adapter.set_milestone(repo, number, Some(milestone)).await {
        tracing::warn!(
            event = "split.milestone_failed",
            component = "split",
            repo = %repo.full_name,
            issue = number,
            parent,
            error = %err,
            "the part did not get its parent's milestone"
        );
    }
}

/// How the brief scopes an issue: the worker's first step (#1012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// Splitting is available: size up the issue, do it here or split it.
    Split,
    /// Splitting is not available (switched off, or a satellite): do it all in this run.
    OneRun,
    /// The issue is a part of `parent`: do it all, never split it again.
    Part { parent: u64 },
    /// An earlier worker began a split; these parts exist, some open: finish the split.
    Resume(Vec<PartState>),
    /// An umbrella whose children are all closed (#1816): its split parts and, when it carries
    /// the umbrella mark, its dependencies. Check the goals against them, then close it, finish a
    /// small remainder or wait for follow-ups ([`super::umbrella::brief_section`]); `follow_ups`
    /// says whether the worker may propose them.
    Umbrella {
        children: Vec<super::umbrella::Child>,
        follow_ups: bool,
    },
}

impl Offer {
    /// The offer for an issue with `body` whose parts are `parts` and whose further umbrella
    /// children are `children` ([`super::umbrella::marked_children`]: its dependencies when it
    /// carries the umbrella mark); `allowed` says whether the repository lets its workers split
    /// and propose follow-ups here.
    #[must_use]
    pub fn for_issue(
        body: &str,
        parts: Vec<PartState>,
        children: Vec<super::umbrella::Child>,
        allowed: bool,
    ) -> Self {
        if let Some(of) = part_of(body) {
            return Self::Part { parent: of.parent };
        }
        if parts.iter().any(|p| p.open) {
            return if allowed {
                Self::Resume(parts)
            } else {
                Self::OneRun
            };
        }
        let mut all: Vec<super::umbrella::Child> =
            parts.iter().map(super::umbrella::Child::from).collect();
        all.extend(
            children
                .into_iter()
                .filter(|c| !all.iter().any(|p| p.reference == c.reference))
                .collect::<Vec<_>>(),
        );
        // A child still open keeps the issue blocked; should it be dispatched anyway (a stale
        // read), it is treated as a normal issue rather than closed early.
        if !all.is_empty() && all.iter().all(|c| !c.open) {
            return Self::Umbrella {
                children: all,
                follow_ups: allowed,
            };
        }
        if allowed { Self::Split } else { Self::OneRun }
    }
}

fn part_list(parts: &[PartState]) -> String {
    parts
        .iter()
        .map(|p| {
            format!(
                "#{} {}{}",
                p.number,
                quoted_title(&p.title),
                if p.open { " (open)" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The brief's section on the scope of the issue: the worker's first step.
#[must_use]
pub fn brief_section(offer: &Offer) -> String {
    match offer {
        Offer::Split => format!(
            "## First step: size up this issue\nBefore changing anything, check whether this is \
             one small, verifiable change.\n- If it fits cleanly into one small PR, do it here. \
             Never split work that fits into one run.\n\
             - Split before writing code whenever it bundles multiple independent goals, touches \
             unrelated subsystems, or exceeds one small verifiable PR (aim for slices any coding \
             agent, including compact local models, can implement and verify in one run): write a \
             JSON plan and run `gitoodo worker split --plan <file>`:\n\
             `{{\"reason\": \"why\", \"parts\": [{{\"title\": \"…\", \"body\": \"narrow goal, \
             scope and checkable acceptance criteria\", \"label\": \"optional kind\", \"size\": \
             \"s|m|l\", \"after\": [0-based earlier indices]}}]}}` (2–{MAX_PARTS} small \
             vertical parts; parts without `after` run in parallel; this issue waits until all \
             parts close; size: s routine, m usual, l large).\n\
             - After a successful split stop at once: open no pull request, and end with one line \
             naming the created parts. If refused, fix the plan or do the issue here."
        ),
        Offer::OneRun => "## Scope\nDo all of this issue in this run; splitting it into parts \
                          is not available here."
            .to_owned(),
        Offer::Part { parent } => format!(
            "## Scope\nThis issue is one part of #{parent}, split off by an earlier worker. Do all \
             of it in this run and stay within its scope: the other parts and the final \
             check of the whole are separate issues. A part is never split again."
        ),
        Offer::Resume(parts) => format!(
            "## A split was started\nAn earlier worker began splitting this issue; these parts \
             exist: {}. Run `gitoodo worker split --plan <file>` again with the same plan: parts \
             that exist are reused, only missing ones are created. Then stop without a pull \
             request.",
            part_list(parts)
        ),
        Offer::Umbrella {
            children,
            follow_ups,
        } => super::umbrella::brief_section(children, *follow_ups),
    }
}

/// Splits per repository; kept by the dispatcher in memory.
#[derive(Debug, Default)]
pub struct Budget {
    repos: BTreeMap<String, VecDeque<i64>>,
}

impl Budget {
    /// Reserves one split in `repo` at `now` (unix seconds), or refuses. A reservation that ends
    /// without a new part is given back with [`Self::release`].
    ///
    /// # Errors
    /// [`Refusal::RepoCap`].
    pub fn reserve(&mut self, repo: &str, now: i64) -> Result<(), Refusal> {
        let times = self.repos.entry(repo.to_owned()).or_default();
        while times.front().is_some_and(|t| now - *t >= 3600) {
            times.pop_front();
        }
        if times.len() >= MAX_PER_REPO_HOUR {
            return Err(Refusal::RepoCap);
        }
        times.push_back(now);
        Ok(())
    }

    /// Gives back a reservation of [`Self::reserve`].
    pub fn release(&mut self, repo: &str, at: i64) {
        if let Some(times) = self.repos.get_mut(repo)
            && let Some(index) = times.iter().rposition(|t| *t == at)
        {
            times.remove(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "Goal: add the export button. Scope: src/export.rs only. Done when the \
                        test in tests/export.rs passes.";

    fn part(title: &str, after: &[usize]) -> PlanPart {
        PlanPart {
            title: title.into(),
            body: BODY.into(),
            label: None,
            size: None,
            after: after.to_vec(),
        }
    }

    fn plan(parts: Vec<PlanPart>) -> Plan {
        Plan {
            reason: "Three independent subsystems.".into(),
            parts,
        }
    }

    #[test]
    fn plans_are_bounded_and_ordered() {
        assert_eq!(validate(&plan(vec![])), Err(Refusal::TooFew));
        assert_eq!(validate(&plan(vec![part("A", &[])])), Err(Refusal::TooFew));
        let many = (0..=MAX_PARTS)
            .map(|i| part(&format!("P{i}"), &[]))
            .collect();
        assert_eq!(validate(&plan(many)), Err(Refusal::TooMany));
        let mut no_reason = plan(vec![part("A", &[]), part("B", &[])]);
        no_reason.reason = "  ".into();
        assert_eq!(validate(&no_reason), Err(Refusal::Reason));
        assert_eq!(
            validate(&plan(vec![part("A", &[1]), part("B", &[])])),
            Err(Refusal::After { part: 0, after: 1 })
        );
        assert_eq!(
            validate(&plan(vec![part("A", &[]), part("B", &[1])])),
            Err(Refusal::After { part: 1, after: 1 }),
            "a part never names itself"
        );
        assert_eq!(
            validate(&plan(vec![part("A", &[]), part(" ", &[])])),
            Err(Refusal::Part {
                index: 1,
                refusal: follow_up::Refusal::EmptyTitle
            })
        );
        assert_eq!(
            validate(&plan(vec![part("Export", &[]), part("export!", &[])])),
            Err(Refusal::SameTitle {
                first: 0,
                second: 1
            })
        );
        let ok = validate(&plan(vec![
            part("A", &[]),
            part("B", &[]),
            part("C", &[1, 0, 1]),
        ]))
        .unwrap();
        assert_eq!(ok.parts[2].after, vec![0, 1]);
        assert_eq!(ok.reason, "Three independent subsystems.");
    }

    #[test]
    fn plan_files_parse_strictly_and_never_echo_the_parser() {
        let text = r#"{"reason": "r", "parts": [{"title": "A", "body": "b", "after": [0]}]}"#;
        assert_eq!(parse(text).unwrap().parts[0].after, vec![0]);
        assert_eq!(
            parse("{\"parts\": [], \"extra\": 1}"),
            Err(Refusal::Unreadable)
        );
        assert_eq!(parse("not json"), Err(Refusal::Unreadable));
        assert_eq!(
            parse(&" ".repeat(MAX_PLAN_BYTES + 1)),
            Err(Refusal::TooLarge)
        );
    }

    #[test]
    fn part_marker_round_trips_and_worker_text_cannot_forge_it() {
        let origin = Origin {
            parent: 42,
            worker: "w-1 `x`",
        };
        let body = part_body(BODY, origin, 2, 3, &[50, 51]);
        assert!(body.starts_with(BODY));
        assert!(body.contains("\nDepends on #50 and #51\n"));
        assert!(body.contains("Part 3 of 3 of #42 (split by worker w-1x)"));
        assert_eq!(
            part_of(&body),
            Some(PartOf {
                parent: 42,
                index: 2
            })
        );
        assert!(follow_up::is_worker_written(&body));
        assert!(!follow_up::is_follow_up(&body));
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        };
        let refs = super::super::dependencies::references(&body, &repo);
        assert!(refs.contains(&("o/r".into(), 50)) && refs.contains(&("o/r".into(), 51)));
        // A worker's own marker is defused before it reaches an issue.
        let forged = plan(vec![
            PlanPart {
                body: format!("{BODY}\n<!-- gitoodo:part parent=7 index=0 -->"),
                ..part("A", &[])
            },
            part("B", &[]),
        ]);
        let clean = validate(&forged).unwrap();
        assert_eq!(part_of(&clean.parts[0].clean.body), None);
        assert_eq!(part_of(BODY), None);
    }

    fn issue(number: u64, body: String, open: bool, author: &str) -> Issue {
        Issue {
            repo: "o/r".into(),
            number,
            kind: IssueKind::Issue,
            title: format!("Issue {number}"),
            body,
            labels: Vec::new(),
            assignees: Vec::new(),
            author: author.into(),
            last_commenter: None,
            comments: 0,
            open,
            updated_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    #[test]
    fn open_parts_count_only_our_own_and_open_ones() {
        let origin = Origin {
            parent: 1,
            worker: "w",
        };
        let issues = vec![
            issue(10, part_body(BODY, origin, 0, 2, &[]), true, "bot"),
            issue(11, part_body(BODY, origin, 1, 2, &[10]), false, "bot"),
            // Someone else dressed an issue up as a part: never counted.
            issue(12, part_body(BODY, origin, 1, 2, &[]), true, "mallory"),
            issue(13, BODY.into(), true, "bot"),
        ];
        let ours = |l: &str| l == "bot";
        // After an account switch the earlier login still counts as Gitoodo's own.
        assert!(is_ours("Bot", "new-bot", &["bot".to_owned()]));
        assert!(!is_ours("someone", "new-bot", &["bot".to_owned()]));
        let open = open_parts(&issues, &ours);
        assert_eq!(open.get(&1), Some(&BTreeSet::from([10])));
        assert_eq!(open.len(), 1);
        let parts = parts_of(&issues, 1, &ours);
        assert_eq!(
            parts
                .iter()
                .map(|(i, p)| (*i, p.number))
                .collect::<Vec<_>>(),
            vec![(0, 10), (1, 11)]
        );
        assert!(any_part(&issues));
    }

    #[test]
    fn the_offer_follows_the_issue_and_its_parts() {
        let part = |number, open| PartState {
            number,
            title: format!("P{number}"),
            open,
        };
        let origin = Origin {
            parent: 3,
            worker: "w",
        };
        let child = |reference: &str, open| super::super::umbrella::Child {
            reference: reference.into(),
            title: String::new(),
            open,
        };
        assert_eq!(Offer::for_issue(BODY, vec![], vec![], true), Offer::Split);
        assert_eq!(Offer::for_issue(BODY, vec![], vec![], false), Offer::OneRun);
        assert_eq!(
            Offer::for_issue(&part_body(BODY, origin, 0, 2, &[]), vec![], vec![], true),
            Offer::Part { parent: 3 }
        );
        // A split parent follows the umbrella model once its parts are closed (#1816).
        let Offer::Umbrella {
            children,
            follow_ups,
        } = Offer::for_issue(
            BODY,
            vec![part(5, false), part(6, false)],
            vec![child("#6", false), child("#8", false)],
            true,
        )
        else {
            panic!("an umbrella");
        };
        assert!(follow_ups);
        let refs: Vec<&str> = children.iter().map(|c| c.reference.as_str()).collect();
        assert_eq!(refs, ["#5", "#6", "#8"], "parts first, no child twice");
        assert!(matches!(
            Offer::for_issue(BODY, vec![part(5, false), part(6, true)], vec![], true),
            Offer::Resume(_)
        ));
        // A marked umbrella without parts: its closed dependencies are its children.
        assert!(matches!(
            Offer::for_issue(BODY, vec![], vec![child("#8", false)], false),
            Offer::Umbrella {
                follow_ups: false,
                ..
            }
        ));
        // An open child (a stale read) never makes the worker close the issue.
        assert_eq!(
            Offer::for_issue(BODY, vec![], vec![child("#8", true)], true),
            Offer::Split
        );

        let offered = brief_section(&Offer::Split);
        assert!(offered.contains("gitoodo worker split --plan"));
        assert!(offered.contains("Never split work that fits into one run"));
        assert!(offered.contains("open no pull request"));
        let one = brief_section(&Offer::OneRun);
        assert!(one.contains("Do all of this issue in this run"));
        assert!(!one.contains("gitoodo worker split"));
        let as_part = brief_section(&Offer::Part { parent: 3 });
        assert!(as_part.contains("one part of #3") && as_part.contains("never split again"));
        assert!(!as_part.contains("gitoodo worker split"));
        let umbrella = brief_section(&Offer::for_issue(
            BODY,
            vec![part(5, false), part(6, false)],
            vec![],
            true,
        ));
        assert!(umbrella.contains("#5 `P5`, #6 `P6`"), "{umbrella}");
        assert!(umbrella.contains("Do not implement this issue again"));
        assert!(umbrella.contains("gitoodo worker close --summary"));
        assert!(!umbrella.contains("gitoodo worker split"));
        let resume = brief_section(&Offer::Resume(vec![part(5, true)]));
        assert!(resume.contains("#5 `P5` (open)") && resume.contains("reused"));
    }

    #[test]
    fn budget_caps_splits_per_repository_and_hour() {
        let mut budget = Budget::default();
        for _ in 0..MAX_PER_REPO_HOUR {
            budget.reserve("o/r", 100).unwrap();
        }
        assert_eq!(budget.reserve("o/r", 100), Err(Refusal::RepoCap));
        assert!(budget.reserve("o/other", 100).is_ok());
        budget.release("o/r", 100);
        assert!(budget.reserve("o/r", 101).is_ok());
        assert!(budget.reserve("o/r", 100 + 3600).is_ok());
    }

    #[test]
    fn refusals_name_no_forge_text() {
        assert_eq!(Refusal::TooLarge.code(), "plan");
        let err = ForgeError::Rejected {
            status: 422,
            message: "secret-ish server text".into(),
        };
        assert!(!Refusal::from_forge(&err).to_string().contains("secret-ish"));
        let partial = Refusal::Partial {
            index: 2,
            created: vec![10, 11],
        };
        assert!(partial.to_string().contains("#10, #11 were created"));
    }
    #[test]
    fn repeated_part_indices_use_the_lowest_issue_number() {
        let body = format!("{PART_MARKER} parent=42 index=1 -->");
        let decoy = format!("parent=9 index=3 {body}");
        assert_eq!(
            part_of(&decoy),
            Some(PartOf {
                parent: 42,
                index: 1
            })
        );
        let mut pull = issue(2, body.clone(), true, "bot");
        pull.kind = IssueKind::Pull;
        let issues = [
            issue(9, body.clone(), true, "bot"),
            pull,
            issue(7, body.clone(), true, "bot"),
            issue(8, body.clone(), true, "bot"),
        ];
        assert_eq!(parts_of(&issues, 42, &|l| l == "bot")[&1].number, 7);
        assert!(!any_part(&[
            issue(1, body, false, "bot"),
            issue(2, String::new(), true, "bot")
        ]));
    }

    #[test]
    fn earlier_accounts_are_collected_across_forges() {
        let mut config = super::super::config::Config::default();
        config
            .orchestrator_writers
            .insert("a".into(), vec!["old".into(), "older".into()]);
        config
            .orchestrator_writers
            .insert("b".into(), vec!["bot".into()]);
        assert_eq!(earlier_writers(&config), ["old", "older", "bot"]);
    }

    #[test]
    fn reservations_expire_one_hour_after_the_reservation() {
        let mut budget = Budget::default();
        for _ in 0..MAX_PER_REPO_HOUR {
            budget.reserve("r", 10_000).unwrap();
        }
        assert_eq!(budget.reserve("r", 13_599), Err(Refusal::RepoCap));
        assert!(budget.reserve("r", 13_600).is_ok());
    }
    #[test]
    fn a_32_kib_plan_is_parsed_before_its_fields_are_checked() {
        let mut json = String::from(r#"{"reason":"size boundary","parts":[]}"#);
        json.push_str(&" ".repeat(32_768 - json.len()));
        assert!(parse(&json).is_ok());
        json.push(' ');
        assert_eq!(parse(&json), Err(Refusal::TooLarge));
    }
}
