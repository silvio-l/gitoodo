//! Completing a release and the release automations (release management rules 9 and 10, #1145).
//!
//! Completing is a deliberate act in the app: [`prepare`] checks the release and shows the plan,
//! [`complete`] raises the event "release completed" ([`ReleaseCompleted`]) as a [`ReleaseRun`]
//! and [`drive`] runs the repository's [`ReleaseStep`]s in order. Nothing else happens on
//! completion: tags, forge releases and scripts are optional steps, not fixed behaviour.
//!
//! - **Completion.** The milestone must be an open release milestone (its title is a version)
//!   whose issues are all closed; otherwise the open ones are listed with the open release
//!   milestones they can move to ([`Refusal::OpenIssues`]), and a request with [`MoveOpen`] moves
//!   them (to another release milestone, or back to `release:next`) before the event. The
//!   version is the one the user confirmed (the suggestion of #1142, editable); it is the
//!   milestone's title from then on, and the tag is named like it after the repository's tag
//!   prefix ([`VersionConfig::tag_prefix`], #2086: `v` makes `v1.5.6`).
//! - **Confirmation.** Steps that cannot be undone ([`ReleaseStep::irreversible`]: tag, forge
//!   release, a command marked irreversible) need a token from the app's [`ConfirmationBook`]
//!   for exactly this plan ([`Plan::fingerprint`]); see [`confirm`]. Without one nothing is
//!   written and no event is raised. Retrying or skipping into an irreversible step needs a new
//!   token for the run.
//! - **Steps.** [`ReleaseStep::CloseMilestone`] (renames it to the version when it differs),
//!   [`ReleaseStep::Notes`] (closed issues and merged pull requests grouped by type, optionally a
//!   CHANGELOG section on a new branch with a pull request, never on the base branch),
//!   [`ReleaseStep::CreateTag`] (annotated, on the commit of the plan: the base branch's head at
//!   completion or a chosen commit), [`ReleaseStep::CreateRelease`] (a draft where the forge has
//!   drafts, with the notes) and [`ReleaseStep::Command`] (a command of the app's configuration in
//!   the user's local checkout through [`crate::automations::command`]: allow-listed environment
//!   without any token, a timeout and an output limit; it gets the version, the tag, the commit,
//!   the items as a JSON file and the notes). Without a configuration a repository runs
//!   [`default_steps`] on every forge.
//! - **Progress.** Every step is pending, running, done, failed (with its output) or skipped,
//!   stored in [`STATE_FILE`] in the state folder after every change, so it survives a restart
//!   (a step that was running then is failed with "interrupted", [`recover`]). A failed step
//!   stops the chain; [`retry`] runs it again, [`skip`] goes past it. Done and skipped steps are
//!   never run again, and tag and release creation check the forge first
//!   ([`crate::forge::release::ensure_tag`], [`crate::forge::release::ensure_release`]).
//! - **Tag taken.** Before anything is written, [`prepare`] looks at the version's tag
//!   ([`crate::forge::release::check_tag`]): on the commit to release it is fine; on another commit
//!   the completion is refused with [`Refusal::TagTaken`] (its date, how far behind it is, its
//!   forge release and the next free version), so the milestone is never closed into a conflict.
//!   The user then publishes under the next free version, releases the existing tag
//!   ([`TagChoice::UseExisting`]) or moves it to the commit ([`TagChoice::Replace`]); the last two
//!   only while the tag has no forge release. A run whose tag or release step meets a taken tag
//!   anyway (made meanwhile, or a run from before this check) keeps the same facts in
//!   [`StepRun::conflict`], and [`resolve`] goes on with one of the three choices
//!   ([`TagResolution`]); a new version renames the closed milestone too.
//!
//! The configuration lives in the app (`release_automations` of the repository's entry in
//! `orchestration.json`), never in the repository. Network only here and in [`crate::forge`].

pub mod confirm;
pub mod notes;
pub mod session;
#[cfg(test)]
mod tests;

pub use confirm::{CONFIRMATION_TTL, ConfirmationBook, Confirmed};
pub use notes::{Group, ItemKind, NoteItem};

use super::catalog;
use super::config::Profile;
use super::version::{MAX_CONFIG_CHARS, ScriptPlace, VersionConfig, tag_name, without_tag_prefix};
use crate::automations::command::{self, Ended, Limits};
use crate::forge::ForgeAdapter;
use crate::forge::maintenance::Milestone;
use crate::forge::release::{
    self, Action, FileCommit, MilestoneEdit, NewRelease, NewTag, ReleaseError, ReleaseState,
    TagCheck, TagOutcome, TagTaken, check_tag, file_path_problem, is_release_title,
    next_free_version, release_version, short_sha, supports_draft_releases, tag_name_problem,
};
use crate::forge::rights::{self, Right};
use crate::model::{ForgeKind, IssueKind, NewPull, Repo};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use time::OffsetDateTime;

/// The runs in the state folder.
pub const STATE_FILE: &str = "release-runs.json";
/// Steps per repository.
pub const MAX_STEPS: usize = 20;
/// Runs kept per repository; older ones are dropped.
pub const RUNS_KEPT: usize = 20;
/// Timeout of a command step unless it sets its own.
pub const DEFAULT_COMMAND_TIMEOUT_SECS: u64 = 600;
/// Longest timeout a command step may set.
pub const MAX_COMMAND_TIMEOUT_SECS: u64 = 3600;
/// Bytes of stdout and of stderr each a command may write.
pub const COMMAND_OUTPUT_BYTES: usize = 1024 * 1024;
/// Longest step name and tag message.
pub const MAX_NAME_CHARS: usize = 80;
/// Longest tag message template.
pub const MAX_MESSAGE_CHARS: usize = 1000;
/// Longest notes passed in `GITOODO_RELEASE_NOTES`; the file always has all of them.
pub const MAX_NOTES_ENV_BYTES: usize = 32 * 1024;

// ---------------------------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------------------------

const fn yes() -> bool {
    true
}

const fn default_timeout() -> u64 {
    DEFAULT_COMMAND_TIMEOUT_SECS
}

/// One automation step of a repository's release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReleaseStep {
    /// Closes the release milestone (renamed to the version first when its title differs).
    CloseMilestone,
    /// The notes from the release's issues and pull requests; with `changelog` (a path such as
    /// `CHANGELOG.md`) also a section in that file on a new branch with a pull request.
    Notes {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        changelog: Option<String>,
    },
    /// An annotated tag named like the version; `message` may use `{version}` (default
    /// "Release {version}").
    CreateTag {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// The forge release of the tag with the notes; a draft where the forge has drafts.
    CreateRelease {
        #[serde(default = "yes")]
        draft: bool,
    },
    /// A command of the app's configuration in the local checkout.
    Command {
        name: String,
        command: String,
        #[serde(default = "default_timeout")]
        timeout_secs: u64,
        /// Whether it changes something that cannot be undone (publishing, uploading); then it
        /// needs the confirmation. On unless the user says otherwise.
        #[serde(default = "yes")]
        irreversible: bool,
    },
}

impl ReleaseStep {
    /// Stable name of the kind of step.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::CloseMilestone => "close_milestone",
            Self::Notes { .. } => "notes",
            Self::CreateTag { .. } => "create_tag",
            Self::CreateRelease { .. } => "create_release",
            Self::Command { .. } => "command",
        }
    }

    /// Whether the step cannot be undone and so needs the confirmation in the app.
    #[must_use]
    pub const fn irreversible(&self) -> bool {
        match self {
            Self::CreateTag { .. } | Self::CreateRelease { .. } => true,
            Self::Command { irreversible, .. } => *irreversible,
            Self::CloseMilestone | Self::Notes { .. } => false,
        }
    }

    const fn needs_commit(&self) -> bool {
        matches!(
            self,
            Self::CreateTag { .. }
                | Self::CreateRelease { .. }
                | Self::Notes { changelog: Some(_) }
        )
    }
}

/// The steps of a repository without its own list, on every forge: close the milestone, the
/// notes, the tag and the forge release as a draft.
#[must_use]
pub fn default_steps() -> Vec<ReleaseStep> {
    vec![
        ReleaseStep::CloseMilestone,
        ReleaseStep::Notes { changelog: None },
        ReleaseStep::CreateTag { message: None },
        ReleaseStep::CreateRelease { draft: true },
    ]
}

/// What is wrong with a step list; `step` is the index, `None` for the list as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepProblem {
    pub step: Option<usize>,
    pub field: String,
    pub code: String,
    pub message: String,
}

fn problem(step: Option<usize>, field: &str, code: &str, message: &str) -> StepProblem {
    StepProblem {
        step,
        field: field.to_owned(),
        code: code.to_owned(),
        message: message.to_owned(),
    }
}

/// The problems of `steps`, empty when they can be stored.
#[must_use]
pub fn validate(steps: &[ReleaseStep]) -> Vec<StepProblem> {
    let mut out = Vec::new();
    if steps.len() > MAX_STEPS {
        out.push(problem(
            None,
            "steps",
            "too_many",
            &format!("at most {MAX_STEPS} steps"),
        ));
    }
    let mut seen = HashSet::new();
    for (i, step) in steps.iter().enumerate() {
        if !matches!(step, ReleaseStep::Command { .. }) && !seen.insert(step.kind()) {
            out.push(problem(
                Some(i),
                "kind",
                "duplicate",
                "each built-in step can be in the list once",
            ));
        }
        match step {
            ReleaseStep::Notes {
                changelog: Some(path),
            } => {
                if let Some(reason) = file_path_problem(path) {
                    out.push(problem(Some(i), "changelog", "path", reason));
                } else if path.chars().count() > MAX_CONFIG_CHARS {
                    out.push(problem(
                        Some(i),
                        "changelog",
                        "too_long",
                        "the path is too long",
                    ));
                }
            }
            ReleaseStep::CreateTag {
                message: Some(message),
            } if message.chars().count() > MAX_MESSAGE_CHARS => {
                out.push(problem(
                    Some(i),
                    "message",
                    "too_long",
                    &format!("at most {MAX_MESSAGE_CHARS} characters"),
                ));
            }
            ReleaseStep::Command {
                name,
                command,
                timeout_secs,
                ..
            } => out.extend(command_problems(i, name, command, *timeout_secs)),
            _ => {}
        }
    }
    out
}

fn command_problems(i: usize, name: &str, command: &str, timeout: u64) -> Vec<StepProblem> {
    let mut out = Vec::new();
    if name.trim().is_empty() {
        out.push(problem(Some(i), "name", "empty", "the step needs a name"));
    } else if name.chars().count() > MAX_NAME_CHARS {
        out.push(problem(
            Some(i),
            "name",
            "too_long",
            &format!("at most {MAX_NAME_CHARS} characters"),
        ));
    }
    if command.trim().is_empty() {
        out.push(problem(
            Some(i),
            "command",
            "empty",
            "the step needs a command",
        ));
    } else if command.chars().count() > MAX_CONFIG_CHARS {
        out.push(problem(
            Some(i),
            "command",
            "too_long",
            &format!("at most {MAX_CONFIG_CHARS} characters"),
        ));
    } else if command.contains('\0') {
        out.push(problem(
            Some(i),
            "command",
            "invalid",
            "the command contains a NUL byte",
        ));
    }
    if timeout == 0 || timeout > MAX_COMMAND_TIMEOUT_SECS {
        out.push(problem(
            Some(i),
            "timeout_secs",
            "range",
            &format!("the timeout is 1 to {MAX_COMMAND_TIMEOUT_SECS} seconds"),
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Completion: request, plan, refusal
// ---------------------------------------------------------------------------------------------

/// Where the open issues of a release go when the user completes it anyway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum MoveOpen {
    /// Another open release milestone.
    Milestone { id: u64 },
    /// No milestone, labelled `release:next` (the next release takes them).
    NextLabel,
}

/// What to do with a version's tag that is on another commit ([`Refusal::TagTaken`]); a new
/// version is simply another [`CompleteRequest::version`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagChoice {
    /// Release the commit the tag is on; nothing newer goes into this release.
    UseExisting,
    /// Move the tag to the commit to release (the old tag is replaced).
    Replace,
}

/// The user's request to complete one release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompleteRequest {
    /// The release milestone's id ([`Milestone::id`]).
    pub milestone: u64,
    /// The confirmed version; the tag is named like it after the repository's tag prefix.
    pub version: String,
    /// The commit to tag; `None` is the base branch's head at completion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_open: Option<MoveOpen>,
    /// The choice for a taken tag; only used while the tag is taken and has no release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<TagChoice>,
}

/// A milestone as a run keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneRef {
    pub id: u64,
    pub title: String,
}

impl From<&Milestone> for MilestoneRef {
    fn from(m: &Milestone) -> Self {
        Self {
            id: m.id,
            title: m.title.clone(),
        }
    }
}

/// An open issue of the release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenIssue {
    pub number: u64,
    pub title: String,
}

/// One step as the plan shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedStep {
    pub step: ReleaseStep,
    pub irreversible: bool,
    /// What it will do, in words.
    pub summary: String,
}

/// What completing will do; the app shows it before the user confirms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub account: String,
    pub repo: String,
    pub milestone: MilestoneRef,
    pub version: String,
    pub tag: String,
    /// The base branch (default branch) when a step needs it.
    pub base: Option<String>,
    /// The commit tag and release go on.
    pub commit: Option<String>,
    pub steps: Vec<PlannedStep>,
    /// The closed issues and merged pull requests for the notes.
    pub items: Vec<NoteItem>,
    /// Open issues that move before the event, and where.
    pub moving: Vec<OpenIssue>,
    pub move_to: Option<MoveOpen>,
    /// The notes as they are now.
    pub notes: String,
    /// Whether a step cannot be undone, so completing needs the confirmation.
    pub needs_confirmation: bool,
    /// The choice taken for the version's tag, which is on another commit ([`Plan::tag_taken`]).
    #[serde(default)]
    pub tag_choice: Option<TagChoice>,
    /// The version's tag as it is now, when it is on another commit and the request chose what
    /// to do with it.
    #[serde(default)]
    pub tag_taken: Option<TagTaken>,
    /// The commit the tag is moved from ([`TagChoice::Replace`]).
    #[serde(default)]
    pub replaces: Option<String>,
    /// What a confirmation is bound to ([`Plan::fingerprint`]).
    pub fingerprint: String,
}

impl Plan {
    /// The hash of everything the confirmation covers: repository, milestone, version, tag,
    /// commit, the steps and the issues that move. The notes are left out (they can still be
    /// edited on a draft release); everything that cannot be undone is in.
    #[must_use]
    pub fn compute_fingerprint(&self) -> String {
        let binding = serde_json::json!({
            "account": self.account,
            "repo": self.repo,
            "milestone": self.milestone,
            "version": self.version,
            "tag": self.tag,
            "base": self.base,
            "commit": self.commit,
            "steps": self.steps.iter().map(|s| &s.step).collect::<Vec<_>>(),
            "moving": self.moving.iter().map(|i| i.number).collect::<Vec<_>>(),
            "move_to": self.move_to,
            "replaces": self.replaces,
        });
        let bytes = serde_json::to_vec(&binding).unwrap_or_default();
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

/// Why a release cannot be completed (or a step not retried) now, in words for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Refusal {
    #[error("the milestone is not on the forge (any more)")]
    MilestoneNotFound,
    #[error("the milestone {title} is no release: its title is not a version")]
    NotARelease { title: String },
    #[error("the release {title} is closed already")]
    Closed { title: String },
    #[error("{message}")]
    BadVersion { message: String },
    #[error("{message}")]
    BadCommit { message: String },
    #[error(
        "{} issue(s) of the release are still open; close them, or move them to another release",
        open.len()
    )]
    OpenIssues {
        open: Vec<OpenIssue>,
        /// The open release milestones they can move to.
        targets: Vec<MilestoneRef>,
    },
    #[error("{message}")]
    BadTarget { message: String },
    #[error("the release automation steps are not valid")]
    InvalidSteps { problems: Vec<StepProblem> },
    #[error("this release was completed already; retry or skip its steps instead")]
    AlreadyCompleted { run: String },
    #[error("{message}")]
    NoBase { message: String },
    /// Irreversible steps without a valid confirmation from the app.
    #[error(
        "these steps cannot be undone and need your confirmation in the app: {}",
        steps.join("; ")
    )]
    NeedsConfirmation { steps: Vec<String> },
    #[error("the run is not known")]
    RunNotFound,
    #[error("the run is going on; wait until its step ends")]
    Busy,
    #[error("{message}")]
    NotRetryable { message: String },
    /// The version's tag is on another commit; nothing was written. The user picks the next free
    /// version, or (without a forge release) the existing tag or moving it ([`TagChoice`]).
    #[error(
        "the tag {} exists already on another commit; publish under the next free version{}",
        taken.tag,
        if taken.release.is_none() { ", release the existing tag or move it" } else { "" }
    )]
    TagTaken {
        taken: Box<TagTaken>,
        /// The next version no tag and no other milestone uses.
        next: Option<String>,
    },
    /// The token lacks a right the steps need (#1139); nothing was written.
    #[error(
        "the token lacks rights this release needs: {}",
        rights.iter().map(|r| r.need.as_str()).collect::<Vec<_>>().join("; ")
    )]
    MissingRights { rights: Vec<RightGap> },
}

/// A right the token lacks for a release, with what grants it on the repository's forge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RightGap {
    /// The right's explanation key, `rights.issues` or `rights.releases`.
    pub key: String,
    /// What to grant, in words ([`rights::need_text`]).
    pub need: String,
}

/// The rights the steps (and moving open issues) need of the token.
fn needed_rights(steps: &[ReleaseStep], moves: bool) -> Vec<Right> {
    let mut needed = Vec::new();
    let mut add = |right: Right| {
        if !needed.contains(&right) {
            needed.push(right);
        }
    };
    if moves {
        add(Right::Issues);
    }
    for step in steps {
        match step {
            ReleaseStep::CloseMilestone => add(Right::Issues),
            ReleaseStep::CreateTag { .. }
            | ReleaseStep::CreateRelease { .. }
            | ReleaseStep::Notes { changelog: Some(_) } => add(Right::Releases),
            ReleaseStep::Notes { changelog: None } | ReleaseStep::Command { .. } => {}
        }
    }
    needed
}

/// Refuses the plan when the token surely lacks a right its steps need.
async fn check_rights(setup: &Setup<'_>, moves: bool) -> Result<(), CompletionError> {
    let needed = needed_rights(setup.steps, moves);
    let missing =
        rights::missing_release_rights(setup.adapter, setup.kind, setup.repo, &needed).await;
    if missing.is_empty() {
        return Ok(());
    }
    Err(Refusal::MissingRights {
        rights: missing
            .iter()
            .map(|m| RightGap {
                key: m.key.to_owned(),
                need: rights::need_text(setup.kind, m.right),
            })
            .collect(),
    }
    .into())
}

/// A completion that did not start.
#[derive(Debug, thiserror::Error)]
pub enum CompletionError {
    #[error(transparent)]
    Refused(Refusal),
    #[error(transparent)]
    Forge(ReleaseError),
    #[error("the release runs could not be stored: {0}")]
    Store(String),
}

impl From<Refusal> for CompletionError {
    fn from(r: Refusal) -> Self {
        Self::Refused(r)
    }
}

/// What [`prepare`] and [`complete`] need of the repository.
pub struct Setup<'a> {
    pub adapter: &'a dyn ForgeAdapter,
    pub kind: ForgeKind,
    pub account: &'a str,
    pub repo: &'a Repo,
    pub steps: &'a [ReleaseStep],
    pub version: &'a VersionConfig,
    pub profile: &'a Profile,
    pub state_dir: &'a Path,
    /// The repository's target branch setting (`RepoConfig::integration_branch`, #2713).
    pub integration: Option<&'a str>,
    /// The repository's own release branch (`RepoConfig::release_branch`): releases are tagged
    /// on it when set, else on the target branch.
    pub release_branch: Option<&'a str>,
}

fn forge_err(
    kind: ForgeKind,
    action: Action,
) -> impl Fn(crate::forge::ForgeError) -> CompletionError {
    move |e| CompletionError::Forge(release::explain(kind, action, e))
}

/// Checks the release and returns what completing would do. Reads the forge, writes nothing.
///
/// # Errors
/// A [`Refusal`] that says what is missing, or the forge's refusal.
pub async fn prepare(
    setup: &Setup<'_>,
    request: &CompleteRequest,
) -> Result<Plan, CompletionError> {
    let problems = validate(setup.steps);
    if !problems.is_empty() {
        return Err(Refusal::InvalidSteps { problems }.into());
    }
    let prefix = setup.version.tag_prefix.as_str();
    let (version, tag_name) = check_version(prefix, &request.version)?;
    let (adapter, kind, repo) = (setup.adapter, setup.kind, setup.repo);
    let milestones = adapter
        .milestones(repo)
        .await
        .map_err(forge_err(kind, Action::ReadMilestones))?;
    let milestone = milestones
        .iter()
        .find(|m| m.id == request.milestone)
        .ok_or(Refusal::MilestoneNotFound)?;
    if !is_release_title(&milestone.title) {
        return Err(Refusal::NotARelease {
            title: milestone.title.clone(),
        }
        .into());
    }
    if !milestone.open {
        return Err(Refusal::Closed {
            title: milestone.title.clone(),
        }
        .into());
    }
    if let Some(run) = runs(setup.state_dir, Some(setup.account), Some(&repo.full_name))
        .into_iter()
        .find(|r| r.event.milestone.id == milestone.id)
    {
        return Err(Refusal::AlreadyCompleted { run: run.id }.into());
    }
    let issues = adapter
        .milestone_issues(repo, milestone)
        .await
        .map_err(forge_err(kind, Action::ReadIssues))?;
    let issues: Vec<_> = issues
        .into_iter()
        .filter(|i| i.issue.kind == IssueKind::Issue)
        .collect();
    let moving: Vec<OpenIssue> = issues
        .iter()
        .filter(|i| i.issue.open)
        .map(|i| OpenIssue {
            number: i.issue.number,
            title: i.issue.title.clone(),
        })
        .collect();
    if !moving.is_empty() {
        check_move(request.move_open.as_ref(), &moving, &milestones, milestone)?;
    }
    check_rights(setup, !moving.is_empty()).await?;
    let pulls = adapter
        .merged_pulls(repo, milestone)
        .await
        .map_err(forge_err(kind, Action::ReadIssues))?;
    let (base, commit) = base_and_commit(setup, request).await?;
    let tag = preflight_tag(setup, request, &tag_name, commit, &milestones, milestone.id).await?;
    let mut items: Vec<NoteItem> = issues
        .iter()
        .filter(|i| !i.issue.open)
        .map(|i| NoteItem {
            kind: ItemKind::Issue,
            number: i.issue.number,
            title: i.issue.title.clone(),
            labels: i.issue.labels.clone(),
            issue_type: i.issue_type.clone(),
            html_url: i.issue.html_url.clone(),
            group: notes::group_of(setup.version, &i.issue.labels, i.issue_type.as_deref()),
        })
        .collect();
    items.extend(pulls.into_iter().map(|p| NoteItem {
        kind: ItemKind::Pull,
        group: notes::group_of(setup.version, &p.labels, None),
        number: p.number,
        title: p.title,
        labels: p.labels,
        issue_type: None,
        html_url: p.html_url,
    }));
    let mut plan = Plan {
        account: setup.account.to_owned(),
        repo: repo.full_name.clone(),
        milestone: milestone.into(),
        tag: tag_name,
        version,
        base,
        commit: tag.commit,
        steps: Vec::new(),
        notes: notes::render(kind, &items),
        items,
        move_to: (!moving.is_empty())
            .then(|| request.move_open.clone())
            .flatten(),
        moving,
        needs_confirmation: setup.steps.iter().any(ReleaseStep::irreversible),
        tag_choice: tag.choice,
        tag_taken: tag.taken,
        replaces: tag.replaces,
        fingerprint: String::new(),
    };
    let facts = Facts::of_plan(&plan);
    let planned = setup
        .steps
        .iter()
        .map(|step| PlannedStep {
            step: step.clone(),
            irreversible: step.irreversible(),
            summary: describe(step, kind, &facts),
        })
        .collect();
    plan.steps = planned;
    plan.fingerprint = plan.compute_fingerprint();
    Ok(plan)
}

/// What the plan does with the version's tag.
#[derive(Default)]
struct TagPlan {
    commit: Option<String>,
    choice: Option<TagChoice>,
    taken: Option<TagTaken>,
    replaces: Option<String>,
}

const fn touches_tag(step: &ReleaseStep) -> bool {
    matches!(
        step,
        ReleaseStep::CreateTag { .. } | ReleaseStep::CreateRelease { .. }
    )
}

/// The preflight of the tag: before anything is written, a tag of the version on another commit
/// refuses the completion with the facts and the choices, unless the request chose one that
/// still fits (no forge release for the tag).
async fn preflight_tag(
    setup: &Setup<'_>,
    request: &CompleteRequest,
    tag: &str,
    commit: Option<String>,
    milestones: &[Milestone],
    this: u64,
) -> Result<TagPlan, CompletionError> {
    let plain = TagPlan {
        commit: commit.clone(),
        ..TagPlan::default()
    };
    let Some(wanted) = commit.filter(|_| setup.steps.iter().any(touches_tag)) else {
        return Ok(plain);
    };
    let (adapter, kind, repo) = (setup.adapter, setup.kind, setup.repo);
    let taken = match check_tag(adapter, kind, repo, tag, &wanted)
        .await
        .map_err(CompletionError::Forge)?
    {
        TagCheck::Free | TagCheck::Here => return Ok(plain),
        TagCheck::Taken(taken) => taken,
    };
    match (request.tag, taken.release.is_none()) {
        (Some(TagChoice::UseExisting), true) => Ok(TagPlan {
            commit: Some(taken.commit.clone()),
            choice: Some(TagChoice::UseExisting),
            taken: Some(taken),
            replaces: None,
        }),
        (Some(TagChoice::Replace), true) => Ok(TagPlan {
            commit: Some(wanted),
            choice: Some(TagChoice::Replace),
            replaces: Some(taken.commit.clone()),
            taken: Some(taken),
        }),
        _ => {
            let prefix = setup.version.tag_prefix.as_str();
            let version = without_tag_prefix(prefix, tag);
            let next = free_version(adapter, repo, prefix, version, milestones, this).await;
            Err(Refusal::TagTaken {
                taken: Box::new(taken),
                next,
            }
            .into())
        }
    }
}

/// The next version after `version` no tag and no other release milestone uses; tags are read
/// without the tag `prefix`. The tags are best effort: a forge that cannot list them still gets a
/// suggestion, which its preview checks.
async fn free_version(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    prefix: &str,
    version: &str,
    milestones: &[Milestone],
    this: u64,
) -> Option<String> {
    let tags = adapter.tag_names(repo).await.unwrap_or_default();
    let titles = milestones
        .iter()
        .filter(|m| m.id != this)
        .filter_map(|m| release_version(&m.title));
    let tags = tags.iter().map(|t| without_tag_prefix(prefix, t.trim()));
    next_free_version(version, tags.chain(titles))
}

/// The confirmed version (without the tag `prefix` when it was typed with it) and its tag name.
fn check_version(prefix: &str, version: &str) -> Result<(String, String), Refusal> {
    let version = without_tag_prefix(prefix, version.trim());
    if release_version(version).is_none() {
        return Err(Refusal::BadVersion {
            message: format!("{version:?} is not a version"),
        });
    }
    let tag = tag_name(prefix, version);
    if let Some(reason) = tag_name_problem(&tag) {
        return Err(Refusal::BadVersion {
            message: format!("{tag:?} cannot be a tag name: {reason}"),
        });
    }
    Ok((version.to_owned(), tag))
}

/// The tag prefix a run was completed with: what its tag has before its version.
fn run_tag_prefix(event: &ReleaseCompleted) -> &str {
    event.tag.strip_suffix(event.version.as_str()).unwrap_or("")
}

fn check_move(
    to: Option<&MoveOpen>,
    open: &[OpenIssue],
    milestones: &[Milestone],
    this: &Milestone,
) -> Result<(), Refusal> {
    let targets: Vec<&Milestone> = milestones
        .iter()
        .filter(|m| m.open && m.id != this.id && is_release_title(&m.title))
        .collect();
    match to {
        None => Err(Refusal::OpenIssues {
            open: open.to_vec(),
            targets: targets.into_iter().map(MilestoneRef::from).collect(),
        }),
        Some(MoveOpen::NextLabel) => Ok(()),
        Some(MoveOpen::Milestone { id }) if targets.iter().any(|m| m.id == *id) => Ok(()),
        Some(MoveOpen::Milestone { .. }) => Err(Refusal::BadTarget {
            message: "the open issues can only move to another open release milestone".to_owned(),
        }),
    }
}

async fn base_and_commit(
    setup: &Setup<'_>,
    request: &CompleteRequest,
) -> Result<(Option<String>, Option<String>), CompletionError> {
    let needs = setup.steps.iter().any(ReleaseStep::needs_commit);
    if !needs {
        return Ok((None, None));
    }
    let (adapter, kind, repo) = (setup.adapter, setup.kind, setup.repo);
    let base =
        crate::repo_branches::release_base(adapter, repo, setup.integration, setup.release_branch)
            .await
            .map_err(forge_err(kind, Action::ReadFiles))?
            .ok_or_else(|| Refusal::NoBase {
                message: "the forge does not name the repository's default branch".to_owned(),
            })?;
    let commit = match request.commit.as_deref().map(str::trim) {
        Some(commit) if !commit.is_empty() => {
            let hex = commit.chars().all(|c| c.is_ascii_hexdigit());
            if !hex || !(7..=64).contains(&commit.len()) {
                return Err(Refusal::BadCommit {
                    message: "the commit must be a SHA of 7 to 64 hex digits".to_owned(),
                }
                .into());
            }
            commit.to_ascii_lowercase()
        }
        _ => adapter
            .branch_head(repo, &base)
            .await
            .map_err(forge_err(kind, Action::ReadFiles))?
            .ok_or_else(|| Refusal::NoBase {
                message: format!("the base branch {base} is not on the forge"),
            })?,
    };
    Ok((Some(base), Some(commit)))
}

fn short(commit: Option<&str>) -> String {
    commit.map_or_else(|| "?".to_owned(), |c| c.chars().take(10).collect())
}

/// What a step summary says: the plan's facts, or a run's after a change ([`resolve`]).
struct Facts<'a> {
    milestone: &'a str,
    version: &'a str,
    tag: &'a str,
    base: Option<&'a str>,
    commit: Option<&'a str>,
    items: &'a [NoteItem],
    replaces: Option<&'a str>,
    existing: bool,
}

impl<'a> Facts<'a> {
    fn of_plan(plan: &'a Plan) -> Self {
        Self {
            milestone: &plan.milestone.title,
            version: &plan.version,
            tag: &plan.tag,
            base: plan.base.as_deref(),
            commit: plan.commit.as_deref(),
            items: &plan.items,
            replaces: plan.replaces.as_deref(),
            existing: plan.tag_choice == Some(TagChoice::UseExisting),
        }
    }

    fn of_run(run: &'a ReleaseRun) -> Self {
        let event = &run.event;
        Self {
            milestone: &event.milestone.title,
            version: &event.version,
            tag: &event.tag,
            base: event.base.as_deref(),
            commit: event.commit.as_deref(),
            items: &run.items,
            replaces: event.replaces.as_deref(),
            existing: false,
        }
    }
}

fn describe(step: &ReleaseStep, kind: ForgeKind, plan: &Facts<'_>) -> String {
    match step {
        ReleaseStep::CloseMilestone
            if plan.milestone == plan.version || plan.milestone == plan.tag =>
        {
            format!("Close the milestone {}", plan.milestone)
        }
        ReleaseStep::CloseMilestone => format!(
            "Rename the milestone {} to {} and close it",
            plan.milestone, plan.version
        ),
        ReleaseStep::Notes { changelog } => {
            let issues = plan
                .items
                .iter()
                .filter(|i| i.kind == ItemKind::Issue)
                .count();
            let pulls = plan.items.len() - issues;
            let mut text = format!("Notes from {issues} issue(s) and {pulls} pull request(s)");
            if let Some(path) = changelog {
                text.push_str(&format!(
                    ", proposed as a section of {path} in a pull request into {}",
                    plan.base.unwrap_or("the base branch")
                ));
            }
            text
        }
        ReleaseStep::CreateTag { .. } if plan.existing => format!(
            "Use the existing tag {} on commit {}",
            plan.tag,
            short(plan.commit)
        ),
        ReleaseStep::CreateTag { .. } if plan.replaces.is_some() => format!(
            "Move the tag {} from commit {} to commit {}",
            plan.tag,
            short(plan.replaces),
            short(plan.commit)
        ),
        ReleaseStep::CreateTag { .. } => format!(
            "Create the annotated tag {} on commit {}",
            plan.tag,
            short(plan.commit)
        ),
        ReleaseStep::CreateRelease { draft: true } if supports_draft_releases(kind) => {
            format!("Create the forge release {} as a draft", plan.tag)
        }
        ReleaseStep::CreateRelease { draft: true } => format!(
            "Create and publish the forge release {} (this forge has no drafts)",
            plan.tag
        ),
        ReleaseStep::CreateRelease { draft: false } => {
            format!("Create and publish the forge release {}", plan.tag)
        }
        ReleaseStep::Command { name, command, .. } => {
            format!("Run \"{name}\" in the local checkout: {command}")
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The run: event, steps, store
// ---------------------------------------------------------------------------------------------

/// The event "release completed": raised once per release, when the user completes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseCompleted {
    pub account: String,
    pub repo: String,
    pub milestone: MilestoneRef,
    pub version: String,
    pub tag: String,
    pub base: Option<String>,
    pub commit: Option<String>,
    /// The commit the tag is moved away from, when the user chose to move it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// The plan's fingerprint the user confirmed (after a [`resolve`], one derived from it).
    pub fingerprint: String,
    /// The user chose to pause the repository's autopilot with this completion, so it does not
    /// go on with the next release on its own; the app stored the pause before the steps ran
    /// ([`note_paused`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused_autopilot: bool,
}

/// Where a step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

/// One step of a run with its progress and result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepRun {
    pub step: ReleaseStep,
    pub irreversible: bool,
    pub summary: String,
    pub state: StepState,
    /// One line: what it did, or why it failed and what to do.
    #[serde(default)]
    pub result: String,
    /// A bounded excerpt of a command's output (no escape sequences, secrets scrubbed).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
    /// The forge page of what it made (release, pull request).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub started_at: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub attempts: u32,
    /// The tag or release step met the version's tag on another commit: the facts and the next
    /// free version, for the choices of [`resolve`]. Retrying alone cannot help then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<StepConflict>,
}

/// A taken tag a run's step met, with the next free version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepConflict {
    pub taken: TagTaken,
    pub next: Option<String>,
}

/// Where a run stands as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// Steps are left; nothing runs (waiting for a confirmation or for the start).
    Pending,
    Running,
    /// A step failed; the chain stopped there.
    Failed,
    /// Every step is done or skipped.
    Done,
}

/// The run of the steps of one completed release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseRun {
    pub id: String,
    pub event: ReleaseCompleted,
    pub items: Vec<NoteItem>,
    /// The notes, once the notes step (or the release step) wrote them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub steps: Vec<StepRun>,
    pub status: RunStatus,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

impl ReleaseRun {
    fn settle(&mut self) {
        let states = || self.steps.iter().map(|s| s.state);
        self.status = if states().any(|s| s == StepState::Running) {
            RunStatus::Running
        } else if states().any(|s| s == StepState::Failed) {
            RunStatus::Failed
        } else if states().all(|s| matches!(s, StepState::Done | StepState::Skipped)) {
            RunStatus::Done
        } else {
            RunStatus::Pending
        };
    }

    /// The first step not done or skipped.
    fn next(&self) -> Option<usize> {
        self.steps
            .iter()
            .position(|s| !matches!(s.state, StepState::Done | StepState::Skipped))
    }

    fn irreversible_from(&self, from: usize) -> Vec<String> {
        self.steps
            .iter()
            .skip(from)
            .filter(|s| s.irreversible && !matches!(s.state, StepState::Done | StepState::Skipped))
            .map(|s| s.summary.clone())
            .collect()
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RunFile {
    #[serde(default)]
    runs: Vec<ReleaseRun>,
    /// Runs the user discarded ([`discard`]), newest last, as the log of what they had done.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    discarded: Vec<DiscardedRun>,
}

/// A discarded run as the log keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscardedRun {
    pub run: ReleaseRun,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Whether the milestone was opened again with it.
    pub reopened: bool,
}

static STORE: Mutex<()> = Mutex::new(());
/// Runs a [`drive`] of this process works on.
static ACTIVE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn store_path(state_dir: &Path) -> PathBuf {
    state_dir.join(STATE_FILE)
}

fn load_file(state_dir: &Path) -> RunFile {
    std::fs::read_to_string(store_path(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn update<T>(state_dir: &Path, change: impl FnOnce(&mut RunFile) -> T) -> Result<T, String> {
    let _guard = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut file = load_file(state_dir);
    let out = change(&mut file);
    let bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(state_dir).map_err(|e| e.to_string())?;
    crate::store::fsutil::write_atomic(&store_path(state_dir), &bytes)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// The runs, newest first, optionally of one account and repository. Read only.
#[must_use]
pub fn runs(state_dir: &Path, account: Option<&str>, repo: Option<&str>) -> Vec<ReleaseRun> {
    let _guard = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all: Vec<ReleaseRun> = load_file(state_dir)
        .runs
        .into_iter()
        .filter(|r| account.is_none_or(|a| r.event.account == a))
        .filter(|r| repo.is_none_or(|n| r.event.repo == n))
        .collect();
    all.sort_by(|a, b| b.event.at.cmp(&a.event.at).then(b.id.cmp(&a.id)));
    all
}

/// The repository `full_name` as the account sees it, for [`Setup`] and [`RunEnv`].
///
/// # Errors
/// The forge's refusal, or "not found" when the account cannot see it.
pub async fn find_repo(
    adapter: &dyn ForgeAdapter,
    full_name: &str,
) -> Result<Repo, crate::answer::AnswerError> {
    Ok(crate::answer::find_repo(adapter, full_name).await?)
}

/// The run `id`.
#[must_use]
pub fn run(state_dir: &Path, id: &str) -> Option<ReleaseRun> {
    runs(state_dir, None, None).into_iter().find(|r| r.id == id)
}

fn save_run(state_dir: &Path, run: &ReleaseRun) -> Result<(), String> {
    let mut run = run.clone();
    run.settle();
    run.updated_at = OffsetDateTime::now_utc();
    update(state_dir, |file| {
        if let Some(slot) = file.runs.iter_mut().find(|r| r.id == run.id) {
            *slot = run;
        } else {
            let (account, repo) = (run.event.account.clone(), run.event.repo.clone());
            file.runs.push(run);
            let mut same: Vec<usize> = file
                .runs
                .iter()
                .enumerate()
                .filter(|(_, r)| r.event.account == account && r.event.repo == repo)
                .map(|(i, _)| i)
                .collect();
            if same.len() > RUNS_KEPT {
                same.sort_by_key(|i| file.runs[*i].event.at);
                let drop: HashSet<usize> = same[..same.len() - RUNS_KEPT].iter().copied().collect();
                let mut i = 0;
                file.runs.retain(|_| {
                    let keep = !drop.contains(&i);
                    i += 1;
                    keep
                });
            }
        }
    })
}

/// Notes on run `id` that the app paused the repository's autopilot with the completion, before
/// its steps run; the release view says so and offers to go on. Returns the run as stored, `None`
/// when there is no run `id`.
///
/// # Errors
/// The store could not be written.
pub fn note_paused(state_dir: &Path, id: &str) -> Result<Option<ReleaseRun>, String> {
    update(state_dir, |file| {
        let run = file.runs.iter_mut().find(|r| r.id == id)?;
        run.event.paused_autopilot = true;
        Some(run.clone())
    })
}

/// After a restart: every step that was running fails with "interrupted", so the user can check
/// the forge and retry (tag and release are idempotent) or skip it. The app calls this once at
/// start, before it runs anything.
///
/// # Errors
/// The store could not be written.
pub fn recover(state_dir: &Path) -> Result<usize, String> {
    update(state_dir, |file| {
        let mut count = 0;
        for run in &mut file.runs {
            for step in &mut run.steps {
                if step.state == StepState::Running {
                    step.state = StepState::Failed;
                    step.result = "interrupted: Gitoodo stopped while this step ran; check the \
                                   forge, then retry or skip it"
                        .to_owned();
                    step.ended_at = Some(OffsetDateTime::now_utc());
                    count += 1;
                }
            }
            run.settle();
        }
        count
    })
}

fn run_id(account: &str, repo: &str, version: &str, at: OffsetDateTime) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    };
    let mut salt = [0_u8; 4];
    let salt = if getrandom::fill(&mut salt).is_ok() {
        salt.iter().map(|b| format!("{b:02x}")).collect()
    } else {
        at.nanosecond().to_string()
    };
    format!(
        "{}-{}-{}-{}-{salt}",
        clean(account),
        clean(repo),
        clean(version),
        at.unix_timestamp()
    )
}

/// Completes the release: checks it again ([`prepare`]), redeems the confirmation `token` for
/// the plan when a step cannot be undone, moves the open issues if asked, and raises the event
/// "release completed" as a new run with every step pending. Run the steps with [`drive`] and the
/// returned proof.
///
/// # Errors
/// [`Refusal::NeedsConfirmation`] without a valid token, any other [`Refusal`] of [`prepare`],
/// or the forge's refusal while moving issues; no event is raised then.
pub async fn complete(
    setup: &Setup<'_>,
    request: &CompleteRequest,
    book: &ConfirmationBook,
    token: Option<&str>,
) -> Result<(ReleaseRun, Option<Confirmed>), CompletionError> {
    let plan = prepare(setup, request).await?;
    let confirmed = token.and_then(|t| book.redeem(t, &plan.fingerprint));
    if plan.needs_confirmation && confirmed.is_none() {
        return Err(Refusal::NeedsConfirmation {
            steps: plan
                .steps
                .iter()
                .filter(|s| s.irreversible)
                .map(|s| s.summary.clone())
                .collect(),
        }
        .into());
    }
    move_open(setup, &plan).await?;
    let at = OffsetDateTime::now_utc();
    let mut run = ReleaseRun {
        id: run_id(setup.account, &plan.repo, &plan.version, at),
        event: ReleaseCompleted {
            account: plan.account.clone(),
            repo: plan.repo.clone(),
            milestone: plan.milestone.clone(),
            version: plan.version.clone(),
            tag: plan.tag.clone(),
            base: plan.base.clone(),
            commit: plan.commit.clone(),
            replaces: plan.replaces.clone(),
            at,
            fingerprint: plan.fingerprint.clone(),
            paused_autopilot: false,
        },
        items: plan.items.clone(),
        notes: None,
        steps: plan
            .steps
            .iter()
            .map(|s| StepRun {
                step: s.step.clone(),
                irreversible: s.irreversible,
                summary: s.summary.clone(),
                state: StepState::Pending,
                result: String::new(),
                output: String::new(),
                link: None,
                started_at: None,
                ended_at: None,
                attempts: 0,
                conflict: None,
            })
            .collect(),
        status: RunStatus::Pending,
        updated_at: at,
    };
    run.settle();
    save_run(setup.state_dir, &run).map_err(CompletionError::Store)?;
    Ok((run, confirmed))
}

async fn move_open(setup: &Setup<'_>, plan: &Plan) -> Result<(), CompletionError> {
    let Some(to) = &plan.move_to else {
        return Ok(());
    };
    let (adapter, kind, repo) = (setup.adapter, setup.kind, setup.repo);
    let label = setup.profile.name(catalog::RELEASE_NEXT).to_owned();
    for issue in &plan.moving {
        match to {
            MoveOpen::Milestone { id } => adapter
                .set_milestone(repo, issue.number, Some(*id))
                .await
                .map_err(forge_err(kind, Action::WriteMilestones))?,
            MoveOpen::NextLabel => {
                adapter
                    .set_milestone(repo, issue.number, None)
                    .await
                    .map_err(forge_err(kind, Action::WriteMilestones))?;
                adapter
                    .add_labels(
                        repo,
                        issue.number,
                        IssueKind::Issue,
                        std::slice::from_ref(&label),
                    )
                    .await
                    .map_err(forge_err(kind, Action::WriteMilestones))?;
            }
        }
    }
    Ok(())
}

/// Readies step `index` of run `id` to run again (it failed, or waits for a confirmation).
/// When it or a later step cannot be undone, `token` must confirm the run's plan. Then [`drive`]
/// with the returned proof.
///
/// # Errors
/// A [`Refusal`]: unknown run, a step that is running, done or not the next one, or a missing
/// confirmation.
pub fn retry(
    state_dir: &Path,
    id: &str,
    index: usize,
    book: &ConfirmationBook,
    token: Option<&str>,
) -> Result<(ReleaseRun, Option<Confirmed>), CompletionError> {
    resume(state_dir, id, index, book, token, false)
}

/// Skips step `index` of run `id` (it failed, or waits) and readies the chain to go on after it;
/// a later step that cannot be undone needs `token` as with [`retry`].
///
/// # Errors
/// As [`retry`].
pub fn skip(
    state_dir: &Path,
    id: &str,
    index: usize,
    book: &ConfirmationBook,
    token: Option<&str>,
) -> Result<(ReleaseRun, Option<Confirmed>), CompletionError> {
    resume(state_dir, id, index, book, token, true)
}

fn resume(
    state_dir: &Path,
    id: &str,
    index: usize,
    book: &ConfirmationBook,
    token: Option<&str>,
    skip: bool,
) -> Result<(ReleaseRun, Option<Confirmed>), CompletionError> {
    let mut run = run(state_dir, id).ok_or(Refusal::RunNotFound)?;
    if is_active(id) {
        return Err(Refusal::Busy.into());
    }
    let Some(step) = run.steps.get(index) else {
        return Err(Refusal::NotRetryable {
            message: "the run has no such step".to_owned(),
        }
        .into());
    };
    if !matches!(step.state, StepState::Failed | StepState::Pending) {
        return Err(Refusal::NotRetryable {
            message: "only a failed or waiting step can be retried or skipped; done steps are \
                      never run again"
                .to_owned(),
        }
        .into());
    }
    if run.next() != Some(index) {
        return Err(Refusal::NotRetryable {
            message: "the steps run in order: retry or skip the first step that is not done"
                .to_owned(),
        }
        .into());
    }
    let ahead = run.irreversible_from(if skip { index + 1 } else { index });
    let confirmed = token.and_then(|t| book.redeem(t, &run.event.fingerprint));
    if !ahead.is_empty() && confirmed.is_none() {
        return Err(Refusal::NeedsConfirmation { steps: ahead }.into());
    }
    let now = OffsetDateTime::now_utc();
    let step = &mut run.steps[index];
    if skip {
        step.state = StepState::Skipped;
        step.result = "skipped".to_owned();
        step.ended_at = Some(now);
    } else {
        step.state = StepState::Pending;
        step.result = String::new();
        step.output = String::new();
    }
    step.conflict = None;
    save_run(state_dir, &run).map_err(CompletionError::Store)?;
    run.settle();
    Ok((run, confirmed))
}

/// Discards run `id`, which failed or waits: it leaves the list of runs (the log in
/// [`STATE_FILE`] keeps it, [`discarded`]) and nothing it did on the forge is undone. With
/// `reopen` the milestone it closed opens again, so the release can be completed anew; that is
/// refused when the run did not close it.
///
/// # Errors
/// [`Refusal::RunNotFound`], [`Refusal::Busy`], [`Refusal::NotRetryable`] for a done run or a
/// milestone it did not close, the forge's refusal to reopen (then nothing is discarded), or a
/// store failure.
pub async fn discard(
    env: &RunEnv<'_>,
    id: &str,
    reopen: bool,
) -> Result<DiscardedRun, CompletionError> {
    let found = run(env.state_dir, id).ok_or(Refusal::RunNotFound)?;
    if is_active(id) || found.status == RunStatus::Running {
        return Err(Refusal::Busy.into());
    }
    if found.status == RunStatus::Done {
        return Err(Refusal::NotRetryable {
            message: "a finished release is not discarded".to_owned(),
        }
        .into());
    }
    if reopen {
        if !closed_milestone(&found) {
            return Err(Refusal::NotRetryable {
                message: "this run did not close the milestone".to_owned(),
            }
            .into());
        }
        reopen_milestone(env, found.event.milestone.id).await?;
    }
    let entry = DiscardedRun {
        run: found,
        at: OffsetDateTime::now_utc(),
        reopened: reopen,
    };
    let logged = entry.clone();
    update(env.state_dir, move |file| {
        file.runs.retain(|r| r.id != logged.run.id);
        file.discarded.push(logged);
        let over = file.discarded.len().saturating_sub(RUNS_KEPT);
        file.discarded.drain(..over);
    })
    .map_err(CompletionError::Store)?;
    Ok(entry)
}

/// The discarded runs, oldest first. Read only.
#[must_use]
pub fn discarded(state_dir: &Path) -> Vec<DiscardedRun> {
    let _guard = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    load_file(state_dir).discarded
}

/// Whether the run's step closed the milestone.
fn closed_milestone(run: &ReleaseRun) -> bool {
    run.steps
        .iter()
        .any(|s| s.step == ReleaseStep::CloseMilestone && s.state == StepState::Done)
}

async fn reopen_milestone(env: &RunEnv<'_>, id: u64) -> Result<(), CompletionError> {
    let (adapter, kind, repo) = (env.adapter, env.kind, env.repo);
    let all = adapter
        .milestones(repo)
        .await
        .map_err(forge_err(kind, Action::ReadMilestones))?;
    let Some(milestone) = all.iter().find(|m| m.id == id) else {
        return Err(Refusal::MilestoneNotFound.into());
    };
    if milestone.open {
        return Ok(());
    }
    let edit = MilestoneEdit {
        open: Some(true),
        ..MilestoneEdit::default()
    };
    release::edit_milestone(adapter, kind, repo, milestone, &edit)
        .await
        .map(|_| ())
        .map_err(CompletionError::Forge)
}

/// How the user goes on at a tag or release step that met the version's tag on another commit
/// ([`StepRun::conflict`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "choice", rename_all = "snake_case")]
pub enum TagResolution {
    /// Publish under `version` instead: tag, release and the milestone (renamed if it was closed
    /// already) take it.
    NextVersion { version: String },
    /// Release the commit the tag is on.
    UseExisting,
    /// Move the tag to the run's commit.
    Replace,
}

/// Goes on at step `index` of run `id`, which met the version's tag on another commit, with the
/// user's `choice`: it checks the forge again, changes the run (a new version renames the closed
/// milestone and runs a changelog step again for it), readies the step and returns the proof for
/// [`drive`]. `token` must confirm the run as for [`retry`].
///
/// # Errors
/// A [`Refusal`]: unknown or running run, a step that is not the failed tag or release step, a
/// missing confirmation, a bad or taken version, or a tag that has a forge release now
/// ([`Refusal::TagTaken`] with the facts as they are); or the forge's refusal to rename the
/// milestone.
pub async fn resolve(
    env: &RunEnv<'_>,
    id: &str,
    index: usize,
    choice: &TagResolution,
    book: &ConfirmationBook,
    token: Option<&str>,
) -> Result<(ReleaseRun, Option<Confirmed>), CompletionError> {
    let mut run = run(env.state_dir, id).ok_or(Refusal::RunNotFound)?;
    if is_active(id) {
        return Err(Refusal::Busy.into());
    }
    let fits = run.steps.get(index).is_some_and(|s| {
        s.state == StepState::Failed && touches_tag(&s.step) && run.next() == Some(index)
    });
    if !fits {
        return Err(Refusal::NotRetryable {
            message: "only the failed tag or release step can go on with another tag".to_owned(),
        }
        .into());
    }
    let Some(confirmed) = token.and_then(|t| book.redeem(t, &run.event.fingerprint)) else {
        return Err(Refusal::NeedsConfirmation {
            steps: run.irreversible_from(index),
        }
        .into());
    };
    let Some(commit) = run.event.commit.clone() else {
        return Err(Refusal::NotRetryable {
            message: "the run has no commit; complete the release again".to_owned(),
        }
        .into());
    };
    let (adapter, kind, repo) = (env.adapter, env.kind, env.repo);
    let forge = |e| CompletionError::Forge(e);
    match choice {
        TagResolution::UseExisting | TagResolution::Replace => {
            match check_tag(adapter, kind, repo, &run.event.tag, &commit)
                .await
                .map_err(forge)?
            {
                TagCheck::Taken(taken) if taken.release.is_some() => {
                    let next = step_conflict(env, &run).await.and_then(|c| c.next);
                    return Err(Refusal::TagTaken {
                        taken: Box::new(taken),
                        next,
                    }
                    .into());
                }
                TagCheck::Taken(taken) if *choice == TagResolution::UseExisting => {
                    run.event.commit = Some(taken.commit);
                    run.event.replaces = None;
                }
                TagCheck::Taken(taken) => run.event.replaces = Some(taken.commit),
                // Free or on the commit now: the step simply runs again.
                TagCheck::Free | TagCheck::Here => {}
            }
        }
        TagResolution::NextVersion { version } => {
            let prefix = run_tag_prefix(&run.event).to_owned();
            let (version, tag) = check_version(&prefix, version)?;
            if tag == run.event.tag {
                return Err(Refusal::BadVersion {
                    message: format!("{version:?} is the taken version"),
                }
                .into());
            }
            if let TagCheck::Taken(taken) = check_tag(adapter, kind, repo, &tag, &commit)
                .await
                .map_err(forge)?
            {
                let milestones = adapter.milestones(repo).await.unwrap_or_default();
                let next = free_version(
                    adapter,
                    repo,
                    &prefix,
                    &version,
                    &milestones,
                    run.event.milestone.id,
                )
                .await;
                return Err(Refusal::TagTaken {
                    taken: Box::new(taken),
                    next,
                }
                .into());
            }
            if closed_milestone(&run) {
                let title = if run.event.milestone.title == run.event.tag {
                    &tag
                } else {
                    &version
                };
                rename_milestone(env, run.event.milestone.id, title).await?;
                run.event.milestone.title.clone_from(title);
            }
            for step in &mut run.steps {
                if matches!(step.step, ReleaseStep::Notes { changelog: Some(_) })
                    && step.state == StepState::Done
                {
                    step.state = StepState::Pending;
                    step.result = String::new();
                }
            }
            run.event.version.clone_from(&version);
            run.event.tag = tag;
            run.event.replaces = None;
        }
    }
    let step = &mut run.steps[index];
    step.state = StepState::Pending;
    step.result = String::new();
    step.output = String::new();
    step.conflict = None;
    let summaries: Vec<String> = {
        let facts = Facts::of_run(&run);
        run.steps
            .iter()
            .map(|s| describe(&s.step, kind, &facts))
            .collect()
    };
    for (step, summary) in run.steps.iter_mut().zip(summaries) {
        if !matches!(step.state, StepState::Done | StepState::Skipped) {
            step.summary = summary;
        }
    }
    let previous = run.event.fingerprint.clone();
    run.event.fingerprint = resolved_fingerprint(&previous, &run.event);
    let confirmed = confirmed.rebind(&run.event.fingerprint);
    save_run(env.state_dir, &run).map_err(CompletionError::Store)?;
    run.settle();
    Ok((run, Some(confirmed)))
}

/// The fingerprint of a run after [`resolve`]: the confirmed one and what changed.
fn resolved_fingerprint(previous: &str, event: &ReleaseCompleted) -> String {
    let binding = serde_json::json!({
        "previous": previous,
        "version": event.version,
        "tag": event.tag,
        "commit": event.commit,
        "replaces": event.replaces,
    });
    let bytes = serde_json::to_vec(&binding).unwrap_or_default();
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Renames the (closed) milestone `id` to `version`; nothing when it is called so already.
async fn rename_milestone(env: &RunEnv<'_>, id: u64, version: &str) -> Result<(), CompletionError> {
    let (adapter, kind, repo) = (env.adapter, env.kind, env.repo);
    let all = adapter
        .milestones(repo)
        .await
        .map_err(forge_err(kind, Action::ReadMilestones))?;
    let Some(milestone) = all.iter().find(|m| m.id == id) else {
        return Err(Refusal::MilestoneNotFound.into());
    };
    if milestone.title == version {
        return Ok(());
    }
    let edit = MilestoneEdit {
        title: Some(version.to_owned()),
        ..MilestoneEdit::default()
    };
    release::edit_milestone(adapter, kind, repo, milestone, &edit)
        .await
        .map(|_| ())
        .map_err(CompletionError::Forge)
}

/// Looks at the forge again for the failed tag or release step of run `id` and stores what it
/// finds in [`StepRun::conflict`]: the taken tag with the next free version, or nothing when the
/// tag is free or on the run's commit now (then a retry works). For runs whose step failed
/// before this check existed, and for a tag that changed on the forge meanwhile. Writes nothing on
/// the forge; the run is returned as it is when no such step failed or the forge cannot be read.
///
/// # Errors
/// [`Refusal::RunNotFound`] or a store failure.
pub async fn refresh_conflict(env: &RunEnv<'_>, id: &str) -> Result<ReleaseRun, CompletionError> {
    let mut run = run(env.state_dir, id).ok_or(Refusal::RunNotFound)?;
    if is_active(id) {
        return Ok(run);
    }
    let Some(index) = run.next() else {
        return Ok(run);
    };
    let step = &run.steps[index];
    if step.state != StepState::Failed || !touches_tag(&step.step) {
        return Ok(run);
    }
    let Some(commit) = run.event.commit.clone() else {
        return Ok(run);
    };
    let conflict = match check_tag(env.adapter, env.kind, env.repo, &run.event.tag, &commit).await {
        Ok(TagCheck::Taken(_)) => step_conflict(env, &run).await,
        Ok(TagCheck::Free | TagCheck::Here) => None,
        Err(_) => return Ok(run),
    };
    if run.steps[index].conflict != conflict {
        run.steps[index].conflict = conflict;
        save_run(env.state_dir, &run).map_err(CompletionError::Store)?;
    }
    run.settle();
    Ok(run)
}

fn is_active(id: &str) -> bool {
    ACTIVE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|a| a == id)
}

struct Claim(String);

impl Claim {
    fn take(id: &str) -> Option<Self> {
        let mut active = ACTIVE.lock().unwrap_or_else(PoisonError::into_inner);
        if active.iter().any(|a| a == id) {
            return None;
        }
        active.push(id.to_owned());
        Some(Self(id.to_owned()))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        ACTIVE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|a| *a != self.0);
    }
}

// ---------------------------------------------------------------------------------------------
// Running the steps
// ---------------------------------------------------------------------------------------------

/// What [`RunEnv::step_ended`] is told: the run as stored and the index of the step that ended.
pub type StepEnded<'a> = dyn Fn(&ReleaseRun, usize) + Send + Sync + 'a;

/// What [`drive`] needs to run the steps.
pub struct RunEnv<'a> {
    pub adapter: &'a dyn ForgeAdapter,
    pub kind: ForgeKind,
    pub repo: &'a Repo,
    /// Where command steps run: the user's local checkout, never a worktree
    /// ([`super::version::script_checkout`]).
    pub checkout: &'a ScriptPlace,
    pub state_dir: &'a Path,
    /// Where a command's inherited environment comes from (the process; a test offers tokens).
    pub inherit: &'a (dyn Fn(&str) -> Option<OsString> + Send + Sync),
    /// Called with the run and the step's index each time a step ended (done or failed) and was
    /// stored, so the app can ask for a poll right after the milestone closed instead of at the
    /// end of the run.
    pub step_ended: Option<&'a StepEnded<'a>>,
}

/// Runs the pending steps of run `id` in order until one fails, one that cannot be undone has no
/// confirmation, or all are done; every change is stored at once. Returns the run as it ended.
///
/// # Errors
/// [`Refusal::RunNotFound`], [`Refusal::Busy`] (it runs already) or a store failure.
pub async fn drive(
    env: &RunEnv<'_>,
    id: &str,
    confirmed: Option<&Confirmed>,
) -> Result<ReleaseRun, CompletionError> {
    let _claim = Claim::take(id).ok_or(Refusal::Busy)?;
    let mut run = run(env.state_dir, id).ok_or(Refusal::RunNotFound)?;
    let store = |run: &ReleaseRun| save_run(env.state_dir, run).map_err(CompletionError::Store);
    while let Some(index) = run.next() {
        if run.steps[index].state != StepState::Pending {
            break;
        }
        if run.steps[index].irreversible
            && !confirmed.is_some_and(|c| c.covers(&run.event.fingerprint))
        {
            run.steps[index].result =
                "waiting for your confirmation in the app: this step cannot be undone".to_owned();
            store(&run)?;
            break;
        }
        let step = &mut run.steps[index];
        step.state = StepState::Running;
        step.attempts += 1;
        step.started_at = Some(OffsetDateTime::now_utc());
        step.ended_at = None;
        step.result = String::new();
        step.output = String::new();
        step.conflict = None;
        store(&run)?;
        let outcome = execute(env, &run, index).await;
        if let Some(notes) = outcome.notes {
            run.notes = Some(notes);
        }
        let step = &mut run.steps[index];
        step.state = if outcome.ok {
            StepState::Done
        } else {
            StepState::Failed
        };
        step.result = outcome.result;
        step.output = outcome.output;
        step.link = outcome.link;
        step.conflict = outcome.conflict;
        step.ended_at = Some(OffsetDateTime::now_utc());
        store(&run)?;
        if let Some(ended) = env.step_ended {
            ended(&run, index);
        }
        if !outcome.ok {
            break;
        }
    }
    run.settle();
    Ok(run)
}

#[derive(Default)]
struct Outcome {
    ok: bool,
    result: String,
    output: String,
    link: Option<String>,
    notes: Option<String>,
    conflict: Option<StepConflict>,
}

impl Outcome {
    fn done(result: impl Into<String>) -> Self {
        Self {
            ok: true,
            result: result.into(),
            ..Self::default()
        }
    }

    fn failed(result: impl Into<String>) -> Self {
        Self {
            ok: false,
            result: crate::logging::redact::scrub(&result.into()),
            ..Self::default()
        }
    }
}

async fn execute(env: &RunEnv<'_>, run: &ReleaseRun, index: usize) -> Outcome {
    match &run.steps[index].step {
        ReleaseStep::CloseMilestone => close_milestone(env, run).await,
        ReleaseStep::Notes { changelog } => write_notes(env, run, changelog.as_deref()).await,
        ReleaseStep::CreateTag { message } => create_tag(env, run, message.as_deref()).await,
        ReleaseStep::CreateRelease { draft } => create_release(env, run, *draft).await,
        ReleaseStep::Command {
            command,
            timeout_secs,
            ..
        } => run_command(env, run, command, *timeout_secs).await,
    }
}

async fn close_milestone(env: &RunEnv<'_>, run: &ReleaseRun) -> Outcome {
    let event = &run.event;
    let all = match env.adapter.milestones(env.repo).await {
        Ok(all) => all,
        Err(e) => {
            return Outcome::failed(
                release::explain(env.kind, Action::ReadMilestones, e).to_string(),
            );
        }
    };
    let Some(milestone) = all.iter().find(|m| m.id == event.milestone.id) else {
        return Outcome::failed(format!(
            "the milestone {} is no longer on the forge",
            event.milestone.title
        ));
    };
    let title = closed_title(event);
    if !milestone.open && milestone.title == title {
        return Outcome::done(format!("the milestone {title} was closed already"));
    }
    let edit = MilestoneEdit {
        title: (milestone.title != title).then(|| title.to_owned()),
        open: milestone.open.then_some(false),
        ..MilestoneEdit::default()
    };
    match release::edit_milestone(env.adapter, env.kind, env.repo, milestone, &edit).await {
        Ok(_) if milestone.title != title => Outcome::done(format!(
            "renamed the milestone {} to {title} and closed it",
            milestone.title
        )),
        Ok(_) => Outcome::done(format!("closed the milestone {title}")),
        Err(e) => Outcome::failed(e.to_string()),
    }
}

/// The title the milestone of a run closes with: the version, or the tag when the milestone is
/// titled like the tag already (`v1.5.6` with the tag prefix `v`), so it is not renamed.
fn closed_title(event: &ReleaseCompleted) -> &str {
    if event.milestone.title == event.tag {
        &event.tag
    } else {
        &event.version
    }
}

fn release_notes(env: &RunEnv<'_>, run: &ReleaseRun) -> String {
    run.notes
        .clone()
        .unwrap_or_else(|| notes::render(env.kind, &run.items))
}

async fn write_notes(env: &RunEnv<'_>, run: &ReleaseRun, changelog: Option<&str>) -> Outcome {
    let text = release_notes(env, run);
    let mut outcome = match changelog {
        None => Outcome::done(format!("notes from {} item(s)", run.items.len())),
        Some(path) => changelog_pull(env, run, path, &text).await,
    };
    outcome.notes = Some(text);
    outcome
}

async fn changelog_pull(env: &RunEnv<'_>, run: &ReleaseRun, path: &str, text: &str) -> Outcome {
    let (adapter, kind, repo) = (env.adapter, env.kind, env.repo);
    let event = &run.event;
    let Some(base) = event.base.as_deref() else {
        return Outcome::failed("the plan has no base branch; complete the release again");
    };
    let read = |e| Outcome::failed(release::explain(kind, Action::ReadFiles, e).to_string());
    let write = |e| Outcome::failed(release::explain(kind, Action::WriteFiles, e).to_string());
    let branch = format!("release/{}-notes", event.tag);
    let title = format!("Release notes for {}", event.version);
    let heads = match adapter.open_pull_heads(repo).await {
        Ok(heads) => heads,
        Err(e) => return read(e),
    };
    if heads.contains(&branch) {
        return Outcome::done(format!("the pull request from {branch} is open already"));
    }
    let branch_there = match adapter.branch_head(repo, &branch).await {
        Ok(head) => head.is_some(),
        Err(e) => return read(e),
    };
    if !branch_there {
        let file = match adapter.file_at(repo, path, base).await {
            Ok(file) => file,
            Err(e) => return read(e),
        };
        if file
            .as_ref()
            .is_some_and(|f| notes::has_section(&f.content, &event.version))
        {
            return Outcome::done(format!(
                "{path} has a section for {} already",
                event.version
            ));
        }
        let head = match adapter.branch_head(repo, base).await {
            Ok(Some(head)) => head,
            Ok(None) => return Outcome::failed(format!("the base branch {base} is gone")),
            Err(e) => return read(e),
        };
        let date = event.at.date().to_string();
        let section = notes::section(&event.version, &date, text);
        let content =
            notes::insert_section(file.as_ref().map_or("", |f| f.content.as_str()), &section);
        let commit = FileCommit {
            base: base.to_owned(),
            base_commit: head,
            branch: branch.clone(),
            path: path.to_owned(),
            content,
            message: format!("docs: {path} for {}", event.version),
            existing: file.map(|f| f.sha),
        };
        if let Err(e) = adapter.commit_file(repo, &commit).await {
            return write(e);
        }
    }
    let pull = NewPull {
        title,
        body: format!(
            "The {path} section of {} from its issues and pull requests.",
            event.version
        ),
        head: branch,
        base: base.to_owned(),
    };
    match adapter.open_pull(repo, &pull).await {
        Ok(pr) => Outcome {
            link: Some(pr.html_url.clone()),
            ..Outcome::done(format!(
                "opened pull request {} for {path}",
                notes::reference(
                    kind,
                    &NoteItem {
                        kind: ItemKind::Pull,
                        number: pr.number,
                        title: String::new(),
                        labels: Vec::new(),
                        issue_type: None,
                        html_url: String::new(),
                        group: Group::Other,
                    }
                )
            ))
        },
        Err(e) => write(e),
    }
}

async fn create_tag(env: &RunEnv<'_>, run: &ReleaseRun, message: Option<&str>) -> Outcome {
    let event = &run.event;
    let Some(commit) = event.commit.clone() else {
        return Outcome::failed("the plan has no commit; complete the release again");
    };
    let message = message
        .filter(|m| !m.trim().is_empty())
        .unwrap_or("Release {version}")
        .replace("{version}", &event.version);
    let new = NewTag {
        name: event.tag.clone(),
        commit,
        message: Some(message),
    };
    let made = match &event.replaces {
        Some(from) => release::replace_tag(env.adapter, env.kind, env.repo, &new, from).await,
        None => release::ensure_tag(env.adapter, env.kind, env.repo, &new).await,
    };
    match made {
        Ok(TagOutcome::Created { tag }) => Outcome::done(format!(
            "created the tag {} on {}",
            tag.name,
            short(Some(&tag.commit))
        )),
        Ok(TagOutcome::Existing { tag }) => Outcome::done(format!(
            "the tag {} was on {} already; nothing changed",
            tag.name,
            short(Some(&tag.commit))
        )),
        Ok(TagOutcome::Moved { tag, from }) => Outcome::done(format!(
            "moved the tag {} from {} to {}",
            tag.name,
            short(Some(&from)),
            short(Some(&tag.commit))
        )),
        Err(e @ ReleaseError::TagConflict { .. }) => conflict_outcome(env, run, &e).await,
        Err(e) => Outcome::failed(e.to_string()),
    }
}

/// A tag or release step that met the version's tag on another commit: failed, with the facts
/// and the next free version so the app can offer the choices instead of a retry.
async fn conflict_outcome(env: &RunEnv<'_>, run: &ReleaseRun, err: &ReleaseError) -> Outcome {
    let mut outcome = Outcome::failed(err.to_string());
    outcome.conflict = step_conflict(env, run).await;
    outcome
}

/// The taken tag of `run` as it is on the forge now; `None` when it is free, on the run's commit
/// or on the commit the run moves it from.
async fn step_conflict(env: &RunEnv<'_>, run: &ReleaseRun) -> Option<StepConflict> {
    let event = &run.event;
    let commit = event.commit.as_deref()?;
    let taken = match check_tag(env.adapter, env.kind, env.repo, &event.tag, commit).await {
        Ok(TagCheck::Taken(taken)) => taken,
        _ => return None,
    };
    if taken.release.is_none()
        && event
            .replaces
            .as_deref()
            .is_some_and(|from| short_sha(from) == short_sha(&taken.commit))
    {
        return None;
    }
    let milestones = env.adapter.milestones(env.repo).await.unwrap_or_default();
    let next = free_version(
        env.adapter,
        env.repo,
        run_tag_prefix(event),
        &event.version,
        &milestones,
        event.milestone.id,
    )
    .await;
    Some(StepConflict { taken, next })
}

async fn create_release(env: &RunEnv<'_>, run: &ReleaseRun, draft: bool) -> Outcome {
    let event = &run.event;
    let renamed = run
        .steps
        .iter()
        .any(|s| s.step == ReleaseStep::CloseMilestone && s.state == StepState::Done);
    let body = release_notes(env, run);
    let new = NewRelease {
        tag: event.tag.clone(),
        target: event.commit.clone(),
        name: event.version.clone(),
        body: body.clone(),
        draft: draft && supports_draft_releases(env.kind),
        prerelease: event.version.contains('-'),
        milestone: Some(if renamed {
            closed_title(event).to_owned()
        } else {
            event.milestone.title.clone()
        }),
    };
    if let (Some(from), Some(commit)) = (&event.replaces, &event.commit) {
        let tag = NewTag {
            name: event.tag.clone(),
            commit: commit.clone(),
            message: Some(format!("Release {}", event.version)),
        };
        match release::replace_tag(env.adapter, env.kind, env.repo, &tag, from).await {
            Ok(_) => {}
            Err(e @ ReleaseError::TagConflict { .. }) => {
                return conflict_outcome(env, run, &e).await;
            }
            Err(e) => return Outcome::failed(e.to_string()),
        }
    }
    match release::ensure_release(env.adapter, env.kind, env.repo, &new).await {
        Err(e @ ReleaseError::TagConflict { .. }) => conflict_outcome(env, run, &e).await,
        Ok(outcome) => {
            let what = match (outcome.state, outcome.release.draft) {
                (ReleaseState::Created, true) => "created the draft release",
                (ReleaseState::Created, false) => "created and published the release",
                (ReleaseState::ExistingDraft, _) => "updated the existing draft release",
                (ReleaseState::ExistingPublished, _) => {
                    "the release was published already; left as it is"
                }
            };
            Outcome {
                link: Some(outcome.release.html_url.clone()).filter(|u| !u.is_empty()),
                notes: Some(body),
                ..Outcome::done(format!("{what} {}", event.tag))
            }
        }
        Err(e) => Outcome::failed(e.to_string()),
    }
}

fn temp_file(prefix: &str, suffix: &str, bytes: &[u8]) -> Result<tempfile::NamedTempFile, String> {
    let mut file = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(suffix)
        .tempfile()
        .map_err(|e| format!("a file for the command could not be created: {e}"))?;
    std::io::Write::write_all(&mut file, bytes)
        .map_err(|e| format!("a file for the command could not be written: {e}"))?;
    Ok(file)
}

/// The environment a command step gets besides the allow-listed variables.
fn command_env(
    run: &ReleaseRun,
    issues: &Path,
    notes_file: &Path,
    notes: &str,
) -> Vec<(&'static str, OsString)> {
    let event = &run.event;
    let mut short_notes = notes.to_owned();
    if short_notes.len() > MAX_NOTES_ENV_BYTES {
        let mut cut = MAX_NOTES_ENV_BYTES;
        while !short_notes.is_char_boundary(cut) {
            cut -= 1;
        }
        short_notes.truncate(cut);
    }
    vec![
        ("GITOODO_RELEASE_VERSION", event.version.clone().into()),
        ("GITOODO_RELEASE_TAG", event.tag.clone().into()),
        (
            "GITOODO_RELEASE_COMMIT",
            event.commit.clone().unwrap_or_default().into(),
        ),
        (
            "GITOODO_RELEASE_BASE",
            event.base.clone().unwrap_or_default().into(),
        ),
        (
            "GITOODO_RELEASE_MILESTONE",
            event.milestone.title.clone().into(),
        ),
        ("GITOODO_RELEASE_ISSUES", issues.as_os_str().to_os_string()),
        ("GITOODO_RELEASE_NOTES", short_notes.into()),
        (
            "GITOODO_RELEASE_NOTES_FILE",
            notes_file.as_os_str().to_os_string(),
        ),
        ("GITOODO_REPO", event.repo.clone().into()),
    ]
}

async fn run_command(env: &RunEnv<'_>, run: &ReleaseRun, command: &str, timeout: u64) -> Outcome {
    let cwd = match env.checkout {
        ScriptPlace::Checkout(path) => path,
        ScriptPlace::Not(reason) => return Outcome::failed(reason.clone()),
    };
    let notes = release_notes(env, run);
    let issues = match serde_json::to_vec_pretty(&run.items)
        .map_err(|e| e.to_string())
        .and_then(|json| temp_file("gitoodo-release-issues-", ".json", &json))
    {
        Ok(file) => file,
        Err(e) => return Outcome::failed(e),
    };
    let notes_file = match temp_file("gitoodo-release-notes-", ".md", notes.as_bytes()) {
        Ok(file) => file,
        Err(e) => return Outcome::failed(e),
    };
    let extra = command_env(run, issues.path(), notes_file.path(), &notes);
    let extra: Vec<(&str, OsString)> = extra.into_iter().collect();
    let limits = Limits {
        timeout: Duration::from_secs(timeout.clamp(1, MAX_COMMAND_TIMEOUT_SECS)),
        output_bytes: COMMAND_OUTPUT_BYTES,
    };
    let out = command::run_with(command, cwd, &extra, limits, env.inherit).await;
    drop((issues, notes_file));
    let mut text = out.stdout;
    text.extend_from_slice(&out.stderr);
    let output = crate::logging::redact::scrub(&crate::automations::prompt::clean_excerpt(&text));
    let mut outcome = match out.ended {
        Ended::Exited(Some(0)) => Outcome::done("the command exited with 0"),
        Ended::Exited(Some(code)) => Outcome::failed(format!(
            "the command exited with {code}; see its output, fix the cause, then retry"
        )),
        Ended::Exited(None) => Outcome::failed("the command was stopped by a signal"),
        Ended::TimedOut => Outcome::failed(format!(
            "the command ran longer than {} s and was stopped; raise the step's timeout or \
             make the command faster, then retry",
            limits.timeout.as_secs()
        )),
        Ended::TooLong => Outcome::failed(format!(
            "the command wrote more than {} KiB and was stopped",
            COMMAND_OUTPUT_BYTES / 1024
        )),
        Ended::NotStarted(err) => Outcome::failed(format!("the command could not start: {err}")),
    };
    outcome.output = output;
    outcome
}

// ---------------------------------------------------------------------------------------------
// Read-only text for the CLI and the chat
// ---------------------------------------------------------------------------------------------

/// The runs as lines for the CLI: one header per run, one line per step.
#[must_use]
pub fn render(runs: &[ReleaseRun]) -> String {
    if runs.is_empty() {
        return "no release completed yet".to_owned();
    }
    let mut out = String::new();
    for run in runs {
        let status = serde_json::to_value(run.status)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        out.push_str(&format!(
            "{} {} ({status}, completed {})\n",
            run.event.repo,
            run.event.version,
            run.event.at.date()
        ));
        for (i, step) in run.steps.iter().enumerate() {
            let state = serde_json::to_value(step.state)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            out.push_str(&format!("  {}. [{state}] {}", i + 1, step.summary));
            if !step.result.is_empty() {
                out.push_str(&format!(" - {}", step.result));
            }
            out.push('\n');
        }
    }
    out
}
