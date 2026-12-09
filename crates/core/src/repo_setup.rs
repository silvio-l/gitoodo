//! Repo setup plan (#398): the recommended profile applied to one repository on any forge
//! (`docs/orchestrator/repo-setup.md`). [`plan`] reads the current state and lists only the
//! steps that are missing; [`apply`] plans again and runs each step on its own, so a second
//! apply finds nothing to do. Nothing here names an account, a path or a script of any person.

use serde::Serialize;

use crate::forge::maintenance::LabelSpec;
use crate::forge::settings::{CiRunners, Pushers, SettingFix};
use crate::forge::setup::NewRepo;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{ForgeKind, MergeMethod, Repo};
use crate::orchestration::prepare::{GrantAccess, WorkerAccess, worker_access};
use crate::readiness::{Fact, Facts, ReadinessProfile, fact, find_repo, gather};

mod baseline;

/// The name of the recommended gate job, and so of the status check merging requires.
pub const GATE_CHECK: &str = "gate";

/// The runner label a Forgejo/Gitea gate workflow names when the forge's runners cannot be
/// listed and none is configured: the label the forge's runners register by default.
pub const DEFAULT_RUNNER_LABEL: &str = "ubuntu-latest";

/// The recommended profile: base branch, squash merges, branches deleted after merge, a base
/// and release branch nobody pushes to directly, a required gate check where a gate workflow
/// reports it, the label catalogue and an optional CI gate.
#[derive(Debug, Clone)]
pub struct SetupProfile {
    /// The repository's target branch: protected, never made the default branch. For a new
    /// repository it is the branch the repository starts with (the person's choice). Empty for an
    /// existing one follows the forge's default branch ([`crate::readiness::target_branch`]).
    pub base_branch: String,
    /// Protected as well when set and different from the base branch.
    pub release_branch: Option<String>,
    pub merge_method: MergeMethod,
    /// Name of the gate workflow job; merging requires it.
    pub gate_check: String,
    pub labels: Vec<LabelSpec>,
    /// Add the bundled gate workflow when the repo has none and the forge has CI.
    pub ci_workflow: bool,
    /// The runner label the gate workflow names on Forgejo/Gitea when the forge's runner list
    /// cannot confirm one ([`pick_runner`]); `None` picks from the runners the forge lists.
    pub runner_label: Option<String>,
    /// The separate account the orchestrator pushes and merges with (the worker account), when
    /// it is not the account that sets the repo up: it gets write access (#380). `None` when the
    /// orchestrator works as the user's own account.
    pub merge_login: Option<String>,
    /// The account that sets the repo up (#2528): the person's own sessions merge with it, so a
    /// merge allowlist of the base branch must name it as well as [`Self::merge_login`].
    pub own_login: Option<String>,
}

impl SetupProfile {
    /// Every account Gitoodo merges with in the repo, each named once (#2528).
    #[must_use]
    pub fn merge_logins(&self) -> Vec<String> {
        let mut logins: Vec<String> = Vec::new();
        for login in [&self.merge_login, &self.own_login].into_iter().flatten() {
            if !login.is_empty() && !logins.iter().any(|l| l.eq_ignore_ascii_case(login)) {
                logins.push(login.clone());
            }
        }
        logins
    }

    /// The recommendation: squash is the default merge style, the gate check is called `gate`.
    #[must_use]
    pub fn recommended(
        base_branch: &str,
        release_branch: Option<&str>,
        labels: Vec<LabelSpec>,
    ) -> Self {
        Self {
            base_branch: base_branch.to_owned(),
            release_branch: release_branch.map(str::to_owned),
            merge_method: MergeMethod::Squash,
            gate_check: GATE_CHECK.to_owned(),
            labels,
            ci_workflow: true,
            runner_label: None,
            merge_login: None,
            own_login: None,
        }
    }
}

/// The repository to set up. `create` is used only when the repo does not exist yet.
#[derive(Debug, Clone)]
pub struct Target {
    pub full_name: String,
    pub create: Option<NewRepo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepKind {
    CreateRepo,
    MergeStyle,
    DeleteBranchAfterMerge,
    RequireGateCheck,
    ProtectBase,
    /// The base branch has a rule that still lets someone push or force-push to it directly:
    /// nobody does any more (Forgejo/Gitea; elsewhere skipped as `unsupported`).
    LockBase,
    ProtectRelease,
    Labels,
    CiWorkflow,
    TestGuidance,
    /// The new project's local folder (#1653): its files pushed as the first commit, or the new
    /// repository cloned into it. Run by the caller through [`LocalStep`].
    LocalCopy,
    /// The repository turned on in Gitoodo with its folder (#1653); written by the app.
    Activate,
    /// The separate merge account ([`SetupProfile::merge_login`]) gets write access, so its
    /// work branches arrive. Run through the [`GrantAccess`] the caller passes.
    WorkerAccess,
    /// The base branch rule limits who may merge and leaves out an account Gitoodo merges with
    /// ([`SetupProfile::merge_logins`], #2528): they are added to its merge allowlist. `detail`
    /// names them, comma-separated.
    MergeAccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub kind: StepKind,
    /// Branch, label names or file path the step is about.
    pub detail: Option<String>,
    /// [`StepKind::CiWorkflow`] on a base branch nobody may push to: the workflow arrives as a
    /// pull request into it ([`GATE_BRANCH_PREFIX`]) instead of a commit on it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_pull: bool,
    #[serde(skip)]
    file: Option<FileSuggestion>,
}

impl Step {
    #[must_use]
    pub const fn new(kind: StepKind, detail: Option<String>) -> Self {
        Self {
            kind,
            detail,
            via_pull: false,
            file: None,
        }
    }

    fn add_file(kind: StepKind, file: FileSuggestion, via_pull: bool) -> Self {
        Self {
            kind,
            detail: Some(file.path.clone()),
            via_pull,
            file: Some(file),
        }
    }
}

/// A step the plan leaves out although the profile asks for it, with a stable reason code:
/// `unsupported` (the forge cannot do it), `denied` (the token may not read it), `no-ci`
/// (the forge or repo has no CI), `no-template`, `no-runner` (Forgejo/Gitea lists no runner
/// online the gate job could run on), `no-workflow` (the gate check is not required, since no
/// gate workflow exists or is written that reports it), `workflow-failed` (as `no-workflow`,
/// because writing the workflow failed in the same run).
///
/// `no-branch` on the release branch: it does not exist yet, so there is nothing to protect; a
/// later run protects it once it is there.
///
/// `unverified` on the gate check: the workflow names the default runner label, which the forge's
/// runner list could not confirm, so merging does not wait for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub kind: StepKind,
    pub reason: &'static str,
    /// The forge page where the step can be done by hand ([`manual_url`]), or the open pull
    /// request that adds the gate workflow (`pull-open`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl Skipped {
    #[must_use]
    pub const fn new(kind: StepKind, reason: &'static str) -> Self {
        Self {
            kind,
            reason,
            url: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub repo_exists: bool,
    pub steps: Vec<Step>,
    pub skipped: Vec<Skipped>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<FileSuggestion>,
}

/// Generated text a person can consult when the repository has a file of this kind already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileSuggestion {
    pub path: String,
    pub content: String,
}

/// Outcome of one step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepResult {
    pub kind: StepKind,
    pub done: bool,
    /// A [`ForgeError::category`] when the step failed.
    pub error: Option<String>,
    /// The exact permission the token lacks, when the forge refused for that reason.
    pub missing_permission: Option<String>,
    /// What went wrong in words (a local step's git output, never a token).
    pub message: Option<String>,
    /// The step was left out on purpose, with a [`Skipped`] reason: no failure, nothing changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<&'static str>,
    /// The pull request that brings the step's change into the base branch, where the base
    /// branch takes no direct commit ([`StepKind::CiWorkflow`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull: Option<ProposedPull>,
    /// The forge page where the step can be done by hand when the API could not do it
    /// ([`manual_url`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_url: Option<String>,
}

/// A pull request a setup step opened (or found open) on the forge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProposedPull {
    pub number: u64,
    /// As the forge reported it; the app rewrites its origin before showing it.
    pub url: String,
}

impl StepResult {
    /// The step did what it should or was left out on purpose; only a failure is neither.
    #[must_use]
    pub const fn fine(&self) -> bool {
        self.done || self.skipped.is_some()
    }
}

/// Why a step the caller runs failed: a stable code for the app's texts and the detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFailure {
    pub code: String,
    pub message: String,
}

/// The local folder of a new project (#1653), run by the caller (it holds the token).
#[async_trait::async_trait]
pub trait LocalStep: Send + Sync {
    /// Whether the folder fills the repository with its files: the repository is then created
    /// empty, and the folder is pushed right after creating it, before the other steps. Else
    /// the repository is cloned into the folder after all steps.
    fn fills(&self) -> bool;
    /// Pushes the folder or clones into it. Running it again after success changes nothing.
    async fn run(&self, repo: &Repo) -> Result<(), LocalFailure>;
}

/// Path and template of the gate workflow on `forge`.
const fn workflow(forge: ForgeKind) -> (&'static str, &'static str) {
    match forge {
        ForgeKind::Gitea => (
            ".forgejo/workflows/gate.yml",
            include_str!("../templates/ci/gitea.yml"),
        ),
        ForgeKind::GitHub => (
            ".github/workflows/gate.yml",
            include_str!("../templates/ci/github.yml"),
        ),
        ForgeKind::GitLab => (".gitlab-ci.yml", include_str!("../templates/ci/gitlab.yml")),
    }
}

/// The shell step every template runs: `.gitoodo/gate.sh`, or the detected projects' checks.
const CHECKS: &str = include_str!("../templates/ci/checks.sh");

fn render(template: &str, check: &str, branch: &str, runner: &str) -> String {
    let mut out = String::with_capacity(template.len() + CHECKS.len() * 2);
    for line in template.split_inclusive('\n') {
        match line.find("{{checks}}") {
            // The script goes in as a block scalar, each line at the placeholder's indent.
            Some(at) => {
                let indent = &line[..at];
                for script in CHECKS.lines() {
                    if !script.is_empty() {
                        out.push_str(indent);
                        out.push_str(script);
                    }
                    out.push('\n');
                }
            }
            None => out.push_str(line),
        }
    }
    out.replace("{{check}}", check)
        .replace("{{branch}}", branch)
        .replace("{{runner}}", runner)
}

/// The runner the gate job lands on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Runner {
    /// The forge brings its own (GitHub's hosted runners, GitLab's shared ones): the template
    /// names them.
    Hosted,
    /// A label of a runner the forge lists as online.
    Found(String),
    /// The configured label; the forge's runners could not all be listed to confirm it.
    Configured(String),
    /// [`DEFAULT_RUNNER_LABEL`]: nothing is configured and the runners could not be listed, so
    /// the job may never start.
    Unverified(String),
    /// The forge lists every runner, and none online could take the job.
    Missing,
}

impl Runner {
    /// The label the workflow names; `None` for [`Self::Hosted`] and [`Self::Missing`].
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        match self {
            Self::Found(l) | Self::Configured(l) | Self::Unverified(l) => Some(l),
            Self::Hosted | Self::Missing => None,
        }
    }

    /// A job on it reports, so merging may require the gate check without hanging.
    #[must_use]
    pub const fn reports(&self) -> bool {
        matches!(self, Self::Hosted | Self::Found(_) | Self::Configured(_))
    }
}

/// How well `label` suits the gate job (lower is better); `None` for a label of another system.
fn label_rank(label: &str) -> Option<u8> {
    let l = label.to_ascii_lowercase();
    if ["win", "mac", "darwin", "osx", "ios", "android"]
        .iter()
        .any(|other| l.contains(other))
    {
        return None;
    }
    Some(if l == DEFAULT_RUNNER_LABEL {
        0
    } else if l == "gate" || l.ends_with("-gate") || l.ends_with("_gate") {
        1
    } else if l.contains("gate") {
        2
    } else if l.starts_with("ubuntu") {
        3
    } else if l.contains("linux") || l.contains("debian") || l.contains("docker") {
        4
    } else {
        5
    })
}

/// The runner the gate job of a Forgejo/Gitea repository names. A configured label wins when a
/// runner online has it, or when not every runner could be listed. Otherwise the best label of
/// the runners online: the forge's default, one meant for gate jobs, then Linux ones; labels of
/// other systems (Windows, macOS) never. Nothing online in a complete list is
/// [`Runner::Missing`]; an incomplete one falls back to [`DEFAULT_RUNNER_LABEL`], unverified.
#[must_use]
pub fn pick_runner(found: &CiRunners, configured: Option<&str>) -> Runner {
    let online: Vec<&str> = found
        .runners
        .iter()
        .filter(|r| r.online)
        .flat_map(|r| r.labels.iter().map(String::as_str))
        .collect();
    if let Some(wanted) = configured.map(str::trim).filter(|l| !l.is_empty()) {
        if online.contains(&wanted) {
            return Runner::Found(wanted.to_owned());
        }
        return if found.complete {
            Runner::Missing
        } else {
            Runner::Configured(wanted.to_owned())
        };
    }
    let best = online
        .iter()
        .enumerate()
        .filter_map(|(at, l)| label_rank(l).map(|rank| (rank, at, *l)))
        .min();
    match best {
        Some((_, _, label)) => Runner::Found(label.to_owned()),
        None if found.complete => Runner::Missing,
        None => Runner::Unverified(DEFAULT_RUNNER_LABEL.to_owned()),
    }
}

/// The runner of the gate job on `kind` ([`pick_runner`] on Forgejo/Gitea). A forge that cannot
/// list runners counts as an incomplete list.
pub async fn gate_runner(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    configured: Option<&str>,
) -> Runner {
    if kind != ForgeKind::Gitea {
        return Runner::Hosted;
    }
    let found = forge.ci_runners(repo).await.unwrap_or_default();
    pick_runner(&found, configured)
}

/// Whether a gate workflow of `kind` exists on `branch`; `None` when that cannot be read.
async fn has_workflow(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    branch: &str,
) -> Option<bool> {
    forge
        .repo_file_exists(repo, workflow(kind).0, branch)
        .await
        .ok()
}

/// Head branches of the pull requests that bring the gate workflow start with this; a timestamp
/// follows, so a closed proposal never blocks the next one.
pub const GATE_BRANCH_PREFIX: &str = "gitoodo/gate-workflow";
const GUIDANCE_BRANCH_PREFIX: &str = "gitoodo/test-guidance";

/// The base branch takes no direct commit from Gitoodo: it is protected and its rule does not
/// let every writer push (Forgejo/Gitea `enable_push` off or an allowlist, GitHub and GitLab
/// rules that do not say). The gate workflow then arrives as a pull request.
fn base_locked(facts: &Facts) -> bool {
    facts.base_protected == Fact::Known(true)
        && !matches!(facts.direct_push, Some(Pushers::Writers))
}

/// The open pull request into `base` that brings the gate workflow, if there is one. A forge
/// that cannot list pull requests has none.
async fn open_gate_pull(forge: &dyn ForgeAdapter, repo: &Repo, base: &str) -> Option<ProposedPull> {
    open_file_pull(forge, repo, base, GATE_BRANCH_PREFIX).await
}

async fn open_file_pull(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    base: &str,
    prefix: &str,
) -> Option<ProposedPull> {
    let pulls = forge.branch_pulls(repo).await.ok()?;
    pulls
        .into_iter()
        .filter(|p| p.state == crate::forge::branches::PullOpen::Open)
        .filter(|p| p.base.as_deref().is_none_or(|b| b == base))
        .find(|p| p.branch.starts_with(prefix))
        .map(|p| ProposedPull {
            number: p.number,
            url: p.url,
        })
}

/// Adds a setup file on a new branch when the target branch takes no direct commits.
async fn propose_file(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    branch: &str,
    file: &FileSuggestion,
    step: StepKind,
) -> Result<ProposedPull, ForgeError> {
    let (prefix, title) = if step == StepKind::CiWorkflow {
        (GATE_BRANCH_PREFIX, "Add the Gitoodo gate workflow")
    } else {
        (GUIDANCE_BRANCH_PREFIX, "Add repository test guidance")
    };
    if let Some(open) = open_file_pull(forge, repo, branch, prefix).await {
        return Ok(open);
    }
    let head = forge
        .branch_head(repo, branch)
        .await?
        .ok_or_else(|| ForgeError::Rejected {
            status: 422,
            message: "the target branch has no commit".to_owned(),
        })?;
    let stamp = time::OffsetDateTime::now_utc().unix_timestamp();
    let new_branch = format!("{prefix}-{stamp}");
    forge
        .commit_file(
            repo,
            &crate::forge::release::FileCommit {
                base: branch.to_owned(),
                base_commit: head,
                branch: new_branch.clone(),
                path: file.path.clone(),
                content: file.content.clone(),
                message: title.to_owned(),
                existing: None,
            },
        )
        .await?;
    let pull = forge
        .open_pull(
            repo,
            &crate::model::NewPull {
                title: title.to_owned(),
                body: format!(
                    "Adds `{}` through a pull request because `{branch}` takes no direct commits.{}",
                    file.path,
                    if step == StepKind::CiWorkflow {
                        "\n\nAfter merging, run repository setup again to require the gate check."
                    } else { "" },
                ),
                head: new_branch,
                base: branch.to_owned(),
            },
        )
        .await?;
    Ok(ProposedPull {
        number: pull.number,
        url: pull.html_url,
    })
}

/// Writes the gate workflow onto `branch` with the job `check` on `runner`.
async fn write_workflow(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    (branch, check): (&str, &str),
    runner: &Runner,
) -> Result<(), ForgeError> {
    let file = legacy_file(kind, branch, check, runner);
    forge
        .put_repo_file(
            repo,
            &file.path,
            branch,
            &file.content,
            "Add the Gitoodo gate workflow",
        )
        .await
}

fn legacy_file(kind: ForgeKind, branch: &str, check: &str, runner: &Runner) -> FileSuggestion {
    let (path, template) = workflow(kind);
    let label = runner.label().unwrap_or(DEFAULT_RUNNER_LABEL);
    FileSuggestion {
        path: path.into(),
        content: render(template, check, branch, label),
    }
}

/// What [`ensure_gate_workflow`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateWorkflow {
    /// Written now; its job reports the gate check from the next pull request on.
    Written,
    /// Not written: CI is off, no runner could take it, a workflow is there already (and the
    /// check still does not report), or the write failed.
    NotWritten,
    /// Not written: the forge refused the write, as a base branch nobody may push to does.
    Refused,
}

/// Writes the recommended gate workflow onto `branch` where it will report the gate check: CI on,
/// a runner that [`Runner::reports`], and no gate workflow on the branch yet (the fix of the
/// readiness item `reporting-checks`). The status the job reports is [`gate_context`] of [`GATE_CHECK`].
pub async fn ensure_gate_workflow(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    branch: &str,
    runner_label: Option<&str>,
) -> GateWorkflow {
    let ci_off = matches!(forge.repo_settings(repo).await, Ok(s) if s.ci_enabled == Some(false));
    if ci_off || has_workflow(forge, kind, repo, branch).await != Some(false) {
        return GateWorkflow::NotWritten;
    }
    let runner = gate_runner(forge, kind, repo, runner_label).await;
    if !runner.reports() {
        return GateWorkflow::NotWritten;
    }
    match write_workflow(forge, kind, repo, (branch, GATE_CHECK), &runner).await {
        Ok(()) => GateWorkflow::Written,
        Err(ForgeError::Forbidden { .. }) => GateWorkflow::Refused,
        Err(_) => GateWorkflow::NotWritten,
    }
}

/// The status check name the forge reports for the gate job.
#[must_use]
pub fn gate_context(forge: ForgeKind, check: &str) -> String {
    match forge {
        ForgeKind::Gitea => format!("{check} / {check} (pull_request)"),
        ForgeKind::GitHub | ForgeKind::GitLab => check.to_owned(),
    }
}

/// The token permission each step needs on each forge.
#[must_use]
pub const fn permission(forge: ForgeKind, kind: StepKind) -> &'static str {
    match (forge, kind) {
        (ForgeKind::Gitea, StepKind::CreateRepo) => {
            "write:organization (in an organisation) or write:user"
        }
        (_, StepKind::Activate) => "",
        (ForgeKind::Gitea, StepKind::WorkerAccess) => {
            "write:repository and the admin right on the repository"
        }
        (ForgeKind::GitHub, StepKind::WorkerAccess) => {
            "Administration: write (repo scope) and the admin role"
        }
        (ForgeKind::GitLab, StepKind::WorkerAccess) => "api scope and the Maintainer role",
        (ForgeKind::Gitea, StepKind::Labels) => "write:issue",
        (ForgeKind::Gitea, StepKind::LocalCopy) => "write:repository",
        (ForgeKind::Gitea, StepKind::CiWorkflow | StepKind::TestGuidance) => "write:repository",
        (ForgeKind::Gitea, _) => "write:repository and the admin right on the repository",
        (ForgeKind::GitHub, StepKind::CreateRepo) => {
            "repo scope, or Administration: write (organisation)"
        }
        (ForgeKind::GitHub, StepKind::Labels) => "Issues: write (repo scope)",
        (ForgeKind::GitHub, StepKind::LocalCopy | StepKind::TestGuidance) => {
            "Contents: write (repo scope)"
        }
        (ForgeKind::GitHub, StepKind::CiWorkflow) => {
            "Contents: write and Workflows: write (workflow scope)"
        }
        (ForgeKind::GitHub, _) => "Administration: write (repo scope) and the admin role",
        (ForgeKind::GitLab, StepKind::CreateRepo) => {
            "api scope and the right to create projects in the group"
        }
        (ForgeKind::GitLab, StepKind::Labels) => "api scope and the Planner role",
        (ForgeKind::GitLab, StepKind::LocalCopy) => "write_repository scope and the Developer role",
        (ForgeKind::GitLab, StepKind::CiWorkflow | StepKind::TestGuidance) => {
            "api scope and the Developer role"
        }
        (ForgeKind::GitLab, _) => "api scope and the Maintainer role",
    }
}

fn step(kind: StepKind, detail: Option<String>) -> Step {
    Step::new(kind, detail)
}

/// Reads the current state of the repo and lists the steps still missing. A repo that does not
/// exist yet is the single step `create-repo` (when `target.create` is set).
///
/// # Errors
/// [`ForgeError::NotFound`] for a missing repo without `create`; otherwise a read that failed
/// for a reason other than an unsupported setting or a missing permission.
pub async fn plan(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    target: &Target,
    profile: &SetupProfile,
) -> Result<Plan, ForgeError> {
    match find_repo(forge, &target.full_name).await {
        Ok(repo) => {
            let profile = with_target(forge, &repo, profile).await?;
            plan_existing(forge, kind, &repo, &profile).await
        }
        Err(ForgeError::NotFound) if target.create.is_some() => {
            let mut steps = vec![step(StepKind::CreateRepo, Some(target.full_name.clone()))];
            // A new repo has no collaborators: the merge account always needs access there.
            if let Some(login) = &profile.merge_login {
                steps.push(step(StepKind::WorkerAccess, Some(login.clone())));
            }
            Ok(Plan {
                repo_exists: false,
                steps,
                skipped: Vec::new(),
                suggestions: Vec::new(),
            })
        }
        Err(err) => Err(err),
    }
}

/// The steps and skips of a plan being built.
#[derive(Default)]
struct Planned {
    steps: Vec<Step>,
    skipped: Vec<Skipped>,
    suggestions: Vec<FileSuggestion>,
}

impl Planned {
    /// Plans `kind` when `fact` is known and not `wanted`; skips it when it cannot be read.
    fn check(&mut self, kind: StepKind, fact: &Fact<bool>, wanted: bool, detail: Option<String>) {
        match fact {
            Fact::Known(now) if *now != wanted => self.steps.push(step(kind, detail)),
            Fact::Known(_) => {}
            Fact::Unsupported => self.skipped.push(Skipped::new(kind, "unsupported")),
            Fact::Denied => self.skipped.push(Skipped::new(kind, "denied")),
        }
    }
}

async fn plan_existing(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    profile: &SetupProfile,
) -> Result<Plan, ForgeError> {
    // Gitoodo never changes the forge's default branch (#2714): the target branch is protected
    // where it is, and a target branch that does not exist plans nothing for it. `profile` has
    // the target branch resolved already ([`with_target`]), so the steps run on the branch
    // planned for.
    let facts = gather(forge, kind, repo, &profile.base_branch).await?;
    let mut p = Planned::default();
    let base = Some(profile.base_branch.clone());
    let style_ok = match &facts.merge_methods {
        Fact::Known(allowed) => Fact::Known(allowed.contains(&profile.merge_method)),
        Fact::Unsupported => Fact::Unsupported,
        Fact::Denied => Fact::Denied,
    };
    p.check(
        StepKind::MergeStyle,
        &style_ok,
        true,
        Some(crate::readiness::method_name(profile.merge_method).into()),
    );
    p.check(
        StepKind::DeleteBranchAfterMerge,
        &facts.delete_branch_after_merge,
        true,
        None,
    );
    if let Fact::Known(held) = &facts.labels {
        let missing = missing_labels(held, profile);
        if !missing.is_empty() {
            p.steps
                .push(step(StepKind::Labels, Some(missing.join(", "))));
        }
    }
    // A target branch that does not exist has nothing to protect or require; the readiness
    // checklist names it.
    let has_base = facts.target_exists != Fact::Known(false);
    if has_base {
        // The workflow comes before the rule: nobody may push to a protected base branch, Gitoodo's
        // file write included. Its outcome decides whether the gate check may be required.
        let gate = if let Some(gate) = plan_baseline(forge, repo, profile, &facts, &mut p).await? {
            gate
        } else {
            plan_ci(forge, repo, profile, &facts, &mut p.steps, &mut p.skipped).await?
        };
        // The check comes before the protection: Gitea and GitHub create the rule with the check.
        // Only a check something reports is required, or every merge would hang on it.
        match (&facts.required_checks, gate) {
            (Fact::Known(false), Err(reason)) => p
                .skipped
                .push(Skipped::new(StepKind::RequireGateCheck, reason)),
            (_, _) => p.check(
                StepKind::RequireGateCheck,
                &facts.required_checks,
                true,
                Some(profile.gate_check.clone()),
            ),
        }
        p.check(
            StepKind::ProtectBase,
            &facts.base_protected,
            true,
            base.clone(),
        );
        plan_lock(&facts, kind, base, &mut p.steps, &mut p.skipped);
    }
    if let Some(release) = profile
        .release_branch
        .as_ref()
        .filter(|r| **r != profile.base_branch)
    {
        // Read like the base branch: an unreadable branch is skipped with its reason, a failed
        // read fails the plan, and a release branch that does not exist yet has nothing to
        // protect (`no-branch`).
        let protected = match fact(forge.branch_head(repo, release).await)? {
            Fact::Known(None) => None,
            Fact::Known(Some(_)) => Some(match fact(forge.branch_rules(repo, release).await)? {
                Fact::Known(r) => Fact::Known(r.protected),
                Fact::Unsupported => Fact::Unsupported,
                Fact::Denied => Fact::Denied,
            }),
            Fact::Unsupported => Some(Fact::Unsupported),
            Fact::Denied => Some(Fact::Denied),
        };
        match protected {
            Some(protected) => p.check(
                StepKind::ProtectRelease,
                &protected,
                true,
                Some(release.clone()),
            ),
            None => p
                .skipped
                .push(Skipped::new(StepKind::ProtectRelease, "no-branch")),
        }
    }
    plan_worker(forge, repo, profile, &mut p.steps, &mut p.skipped).await;
    if has_base {
        plan_merge_access(forge, repo, profile, &mut p.steps).await;
    }
    for skip in &mut p.skipped {
        if skip.url.is_none() {
            skip.url = skip_url(kind, repo, skip.kind, skip.reason);
        }
    }
    Ok(Plan {
        repo_exists: true,
        steps: p.steps,
        skipped: p.skipped,
        suggestions: p.suggestions,
    })
}

/// [`StepKind::LockBase`]: the base branch's rule still lets someone push or force-push to it
/// directly. Only Forgejo/Gitea change that in place; elsewhere it is skipped as `unsupported`.
/// A new rule ([`StepKind::ProtectBase`]) lets nobody push already, so nothing is planned then.
fn plan_lock(
    facts: &Facts,
    kind: ForgeKind,
    base: Option<String>,
    steps: &mut Vec<Step>,
    skipped: &mut Vec<Skipped>,
) {
    let open = |p: &Option<Pushers>| matches!(p, Some(Pushers::Writers | Pushers::Named(_)));
    if !(open(&facts.direct_push) || open(&facts.force_push)) {
        return;
    }
    if kind == ForgeKind::Gitea {
        steps.push(step(StepKind::LockBase, base));
    } else {
        skipped.push(Skipped::new(StepKind::LockBase, "unsupported"));
    }
}

/// The merge account's write access: planned unless it can write already. A token that may not
/// read the permission skips it as `denied`, a forge without the lookup as `unsupported`; any
/// other failure plans the step, so running it names the error.
async fn plan_worker(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &SetupProfile,
    steps: &mut Vec<Step>,
    skipped: &mut Vec<Skipped>,
) {
    let Some(login) = &profile.merge_login else {
        return;
    };
    let kind = StepKind::WorkerAccess;
    match forge.user_permission(repo, login).await {
        Ok(found) if found.trusted() => {}
        Err(ForgeError::Forbidden { .. }) => skipped.push(Skipped::new(kind, "denied")),
        Err(ForgeError::Rejected { status: 501, .. }) => {
            skipped.push(Skipped::new(kind, "unsupported"))
        }
        Ok(_) | Err(_) => steps.push(step(kind, Some(login.clone()))),
    }
}

/// The accounts of [`SetupProfile::merge_logins`] the base branch's merge allowlist leaves out;
/// planned after [`StepKind::WorkerAccess`], since the allowlist only takes accounts that may
/// write. A rule without an allowlist, or one that cannot be read, plans nothing.
async fn plan_merge_access(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &SetupProfile,
    steps: &mut Vec<Step>,
) {
    let Ok(rules) = forge.branch_rules(repo, &profile.base_branch).await else {
        return;
    };
    let refused: Vec<String> = profile
        .merge_logins()
        .into_iter()
        .filter(|login| rules.may_merge(login) == Some(false))
        .collect();
    if !refused.is_empty() {
        steps.push(step(StepKind::MergeAccess, Some(refused.join(", "))));
    }
}

/// `profile` with the target branch of `repo` filled in when the profile leaves it open.
async fn with_target(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &SetupProfile,
) -> Result<SetupProfile, ForgeError> {
    Ok(SetupProfile {
        base_branch: crate::readiness::target_branch(forge, repo, &profile.base_branch).await?,
        ..profile.clone()
    })
}

fn missing_labels(held: &[String], profile: &SetupProfile) -> Vec<String> {
    profile
        .labels
        .iter()
        .filter(|want| !held.iter().any(|h| h.eq_ignore_ascii_case(&want.name)))
        .map(|l| l.name.clone())
        .collect()
}

/// Plan the baseline files from the same commit, so stack and file presence agree.
async fn plan_baseline(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &SetupProfile,
    facts: &Facts,
    planned: &mut Planned,
) -> Result<Option<Result<(), &'static str>>, ForgeError> {
    let branch = &profile.base_branch;
    let revision = match fact(forge.branch_head(repo, branch).await)? {
        Fact::Known(Some(head)) => head,
        Fact::Known(None) => return Ok(Some(Err("no-workflow"))),
        Fact::Denied | Fact::Unsupported => return Ok(None),
    };
    let entries = match fact(forge.context_root_entries(repo, &revision).await)? {
        Fact::Known(entries) => entries,
        Fact::Unsupported => return Ok(None),
        Fact::Denied => {
            planned
                .skipped
                .push(Skipped::new(StepKind::TestGuidance, "denied"));
            planned
                .skipped
                .push(Skipped::new(StepKind::CiWorkflow, "denied"));
            return Ok(Some(Err("no-workflow")));
        }
    };
    let (guidance, exists) = baseline::guidance(&entries);
    if exists {
        if !baseline::matches(forge, repo, &revision, &guidance).await {
            planned.suggestions.push(guidance);
        }
    } else if let Some(open) = open_file_pull(forge, repo, branch, GUIDANCE_BRANCH_PREFIX).await {
        planned.skipped.push(Skipped {
            url: Some(open.url),
            ..Skipped::new(StepKind::TestGuidance, "pull-open")
        });
    } else {
        planned.steps.push(Step::add_file(
            StepKind::TestGuidance,
            guidance,
            base_locked(facts),
        ));
    }

    let gate =
        plan_baseline_ci(forge, repo, profile, facts, planned, (&revision, &entries)).await?;
    Ok(Some(gate))
}

async fn plan_baseline_ci(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &SetupProfile,
    facts: &Facts,
    planned: &mut Planned,
    (revision, entries): (&str, &[crate::forge::release::RepoEntry]),
) -> Result<Result<(), &'static str>, ForgeError> {
    let step = StepKind::CiWorkflow;
    let branch = &profile.base_branch;
    let kind = facts.forge;
    let settings = fact(forge.repo_settings(repo).await)?;
    if matches!(&settings, Fact::Known(s) if s.ci_enabled == Some(false)) {
        if profile.ci_workflow {
            planned.skipped.push(Skipped::new(step, "no-ci"));
        }
        return Ok(Err("no-workflow"));
    }
    let custom_config = matches!(settings, Fact::Known(s) if s.custom_ci_config);
    let has_ci = match fact(baseline::has_workflows(forge, kind, repo, revision, entries).await)? {
        Fact::Known(has_ci) => has_ci,
        unavailable => {
            if profile.ci_workflow {
                let reason = if unavailable == Fact::Denied {
                    "denied"
                } else {
                    "unsupported"
                };
                planned.skipped.push(Skipped::new(step, reason));
            }
            return Ok(Err("no-workflow"));
        }
    };
    let runner = gate_runner(forge, kind, repo, profile.runner_label.as_deref()).await;
    let file = baseline::workflow(forge, kind, entries, profile, runner.label()).await?;
    if has_ci || custom_config {
        if let Some(file) = file {
            if !custom_config && baseline::matches(forge, repo, revision, &file).await {
                return Ok(if runner.reports() {
                    Ok(())
                } else {
                    Err("unverified")
                });
            }
            if profile.ci_workflow {
                planned.suggestions.push(file);
            }
        }
        // An older Gitoodo gate may already report the check.
        let legacy = legacy_file(kind, branch, &profile.gate_check, &runner);
        return Ok(
            if !custom_config
                && baseline::matches(forge, repo, revision, &legacy).await
                && runner.reports()
            {
                Ok(())
            } else {
                Err("no-workflow")
            },
        );
    }
    if !profile.ci_workflow {
        return Ok(Err("no-workflow"));
    }
    let Some(file) = file else {
        planned.skipped.push(Skipped::new(step, "no-template"));
        return Ok(Err("no-workflow"));
    };
    if runner == Runner::Missing {
        planned.skipped.push(Skipped::new(step, "no-runner"));
        return Ok(Err("no-runner"));
    }
    if let Some(open) = open_gate_pull(forge, repo, branch).await {
        planned.skipped.push(Skipped {
            url: Some(open.url),
            ..Skipped::new(step, "pull-open")
        });
        return Ok(Err("workflow-pull"));
    }
    let locked = base_locked(facts);
    planned.steps.push(Step::add_file(step, file, locked));
    Ok(if locked {
        Err("workflow-pull")
    } else if runner.reports() {
        Ok(())
    } else {
        Err("unverified")
    })
}

/// Plans the gate workflow and tells whether the gate check may be required: `Ok` when a gate
/// workflow is on the base branch or this run writes one whose runner [`Runner::reports`],
/// otherwise the reason the check stays optional (see [`Skipped`]).
async fn plan_ci(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &SetupProfile,
    facts: &Facts,
    steps: &mut Vec<Step>,
    skipped: &mut Vec<Skipped>,
) -> Result<Result<(), &'static str>, ForgeError> {
    let kind = StepKind::CiWorkflow;
    let (path, _) = workflow(facts.forge);
    let base = &profile.base_branch;
    if !profile.ci_workflow {
        // The project's own gate workflow (or one written before) reports the check.
        return Ok(match has_workflow(forge, facts.forge, repo, base).await {
            Some(true) => Ok(()),
            _ => Err("no-workflow"),
        });
    }
    let ci_on = fact(forge.repo_settings(repo).await)?;
    if matches!(&ci_on, Fact::Known(s) if s.ci_enabled == Some(false)) {
        skipped.push(Skipped::new(kind, "no-ci"));
        return Ok(Err("no-workflow"));
    }
    let reason = match fact(forge.repo_file_exists(repo, path, base).await) {
        Ok(Fact::Known(false)) => {
            let runner =
                gate_runner(forge, facts.forge, repo, profile.runner_label.as_deref()).await;
            if runner == Runner::Missing {
                skipped.push(Skipped::new(kind, "no-runner"));
                return Ok(Err("no-runner"));
            }
            // A pull request that brings the workflow is open already: it reports the check
            // once merged, a second one would only compete with it.
            if let Some(open) = open_gate_pull(forge, repo, base).await {
                let mut skip = Skipped::new(kind, "pull-open");
                skip.url = Some(open.url);
                skipped.push(skip);
                return Ok(Err("workflow-pull"));
            }
            let detail = match runner.label() {
                Some(label) => format!("{path} ({label})"),
                None => path.to_owned(),
            };
            let via_pull = base_locked(facts);
            steps.push(Step {
                via_pull,
                ..step(kind, Some(detail))
            });
            return Ok(if via_pull {
                // Until the pull request is merged nothing on the base reports the check, and
                // requiring it now would hold every other pull request.
                Err("workflow-pull")
            } else if runner.reports() {
                Ok(())
            } else {
                Err("unverified")
            });
        }
        Ok(Fact::Known(true)) => return Ok(Ok(())),
        // A forge without file access has no CI to feed; a denied read is not guessed around.
        Ok(Fact::Unsupported) => "no-ci",
        Ok(Fact::Denied) => "denied",
        // The base branch is not there yet (fresh GitHub repo on another default): nothing to read.
        Err(ForgeError::NotFound) => "no-ci",
        Err(err) => return Err(err),
    };
    skipped.push(Skipped::new(kind, reason));
    Ok(Err("no-workflow"))
}

/// Plans and runs every missing step in order, each on its own: a failing step is reported and
/// the others still run. A new repo is created first, then planned again. A second call right
/// after finds nothing to do.
///
/// # Errors
/// Only when the plan itself cannot be read; step failures are in the results.
pub async fn apply(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    target: &Target,
    profile: &SetupProfile,
) -> Result<Vec<StepResult>, ForgeError> {
    apply_with(forge, kind, target, profile, None, None).await
}

/// [`apply`] with the new project's local folder (#1653). A folder that [`LocalStep::fills`] the
/// repository is pushed right after creating it (and again on a later run, which changes nothing
/// once it is up), and the other steps are planned on what it pushed; a failed push stops there,
/// since the steps need the base branch. A folder to clone into comes last.
///
/// `grant` gives the merge account ([`SetupProfile::merge_login`]) write access; without it a
/// planned [`StepKind::WorkerAccess`] fails as `unsupported` rather than being left out quietly.
///
/// # Errors
/// As [`apply`].
pub async fn apply_with(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    target: &Target,
    profile: &SetupProfile,
    local: Option<&dyn LocalStep>,
    grant: Option<&dyn GrantAccess>,
) -> Result<Vec<StepResult>, ForgeError> {
    let mut results = Vec::new();
    // The target branch is resolved once: the steps run on the branch they were planned for.
    let (repo, resolved, mut steps, mut left_out, created) =
        match find_repo(forge, &target.full_name).await {
            Ok(repo) => {
                let resolved = with_target(forge, &repo, profile).await?;
                let first = plan_existing(forge, kind, &repo, &resolved).await?;
                (repo, resolved, first.steps, first.skipped, false)
            }
            Err(ForgeError::NotFound) => {
                let Some(new) = &target.create else {
                    return Err(ForgeError::NotFound);
                };
                match forge.create_repo(new).await {
                    Ok(repo) => {
                        results.push(done(StepKind::CreateRepo));
                        let resolved = with_target(forge, &repo, profile).await?;
                        (repo, resolved, Vec::new(), Vec::new(), true)
                    }
                    Err(err) => {
                        results.push(failed(kind, StepKind::CreateRepo, &err));
                        return Ok(results);
                    }
                }
            }
            Err(err) => return Err(err),
        };
    let profile = &resolved;
    let filling = local.filter(|l| l.fills());
    if let Some(step) = filling {
        let outcome = step.run(&repo).await;
        let ok = outcome.is_ok();
        results.push(local_result(outcome));
        if !ok {
            return Ok(results);
        }
    }
    if created || filling.is_some() {
        let again = plan_existing(forge, kind, &repo, profile).await?;
        (steps, left_out) = (again.steps, again.skipped);
    }
    let mut workflow_failed = false;
    let mut workflow_pull = false;
    for s in steps {
        if s.kind == StepKind::WorkerAccess {
            results.push(worker_step(forge, kind, &repo, s.detail.as_deref(), grant).await);
            continue;
        }
        if matches!(s.kind, StepKind::CiWorkflow | StepKind::TestGuidance) {
            let result = file_step(forge, kind, &repo, profile, &s).await;
            if s.kind == StepKind::CiWorkflow {
                workflow_failed = !result.done;
                workflow_pull = result.pull.is_some();
                if result.done
                    && !workflow_pull
                    && let Some(file) = &s.file
                {
                    // The create-only call may have found that someone added this path
                    // concurrently. Require the check only after confirming our workflow.
                    workflow_failed =
                        !baseline::matches(forge, &repo, &profile.base_branch, file).await;
                }
            }
            results.push(result);
            continue;
        }
        // The check planned on the workflow of this run: without it nothing would report.
        if s.kind == StepKind::RequireGateCheck && workflow_failed {
            results.push(skipped_result(s.kind, "workflow-failed"));
            continue;
        }
        // The workflow waits in a pull request: requiring its check now would hold every other
        // pull request until that one is merged.
        if s.kind == StepKind::RequireGateCheck && workflow_pull {
            results.push(skipped_result(s.kind, "workflow-pull"));
            continue;
        }
        let outcome = run_step(forge, kind, &repo, profile, &s).await;
        results.push(match outcome {
            Ok(()) => done(s.kind),
            Err(err) => failed(kind, s.kind, &err),
        });
    }
    results.extend(left_out.iter().map(|s| {
        let mut result = skipped_result(s.kind, s.reason);
        result.settings_url.clone_from(&s.url);
        result
    }));
    for result in &mut results {
        if result.settings_url.is_none() && !result.fine() {
            result.settings_url = manual_url(kind, &repo, result.kind);
        }
    }
    if let Some(step) = local.filter(|l| !l.fills()) {
        results.push(local_result(step.run(&repo).await));
    }
    Ok(results)
}

/// Gives the merge account `login` write access through `grant` (admin rights are checked
/// first, an account that can write already is left alone) and tells the outcome as a step.
async fn worker_step(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    login: Option<&str>,
    grant: Option<&dyn GrantAccess>,
) -> StepResult {
    let step = StepKind::WorkerAccess;
    let (Some(login), Some(grant)) = (login, grant) else {
        return StepResult {
            kind: step,
            done: false,
            error: Some("unsupported".to_owned()),
            missing_permission: None,
            message: None,
            skipped: None,
            pull: None,
            settings_url: None,
        };
    };
    match worker_access(forge, repo, Some((login, grant))).await {
        WorkerAccess::Own | WorkerAccess::Present { .. } | WorkerAccess::Granted { .. } => {
            done(step)
        }
        WorkerAccess::NoAdmin { .. } => failed(
            kind,
            step,
            &ForgeError::Forbidden {
                missing_scope: None,
            },
        ),
        WorkerAccess::Manual { detail, .. } => StepResult {
            kind: step,
            done: false,
            error: Some(detail),
            missing_permission: None,
            message: None,
            skipped: None,
            pull: None,
            settings_url: None,
        },
        WorkerAccess::Failed { reason, .. } => StepResult {
            kind: step,
            done: false,
            error: Some("failed".to_owned()),
            missing_permission: None,
            message: Some(reason).filter(|m| !m.is_empty()),
            skipped: None,
            pull: None,
            settings_url: None,
        },
    }
}

fn local_result(outcome: Result<(), LocalFailure>) -> StepResult {
    match outcome {
        Ok(()) => done(StepKind::LocalCopy),
        Err(failure) => StepResult {
            kind: StepKind::LocalCopy,
            done: false,
            error: Some(failure.code),
            missing_permission: None,
            message: Some(failure.message).filter(|m| !m.is_empty()),
            skipped: None,
            pull: None,
            settings_url: None,
        },
    }
}

async fn run_step(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    profile: &SetupProfile,
    s: &Step,
) -> Result<(), ForgeError> {
    let base = profile.base_branch.clone();
    let setting = match s.kind {
        StepKind::CreateRepo
        | StepKind::CiWorkflow
        | StepKind::TestGuidance
        | StepKind::LocalCopy
        | StepKind::Activate
        | StepKind::WorkerAccess => return Ok(()),
        StepKind::MergeStyle => SettingFix::AllowMergeMethod(profile.merge_method),
        StepKind::DeleteBranchAfterMerge => SettingFix::DeleteBranchAfterMerge(true),
        StepKind::RequireGateCheck => SettingFix::RequireCheck {
            branch: base,
            context: gate_context(kind, &profile.gate_check),
        },
        StepKind::ProtectBase => SettingFix::ProtectBranch(base),
        StepKind::MergeAccess => {
            // Each call adds one account and leaves an allowed one alone.
            for login in profile.merge_logins() {
                let allow = SettingFix::AllowMerge {
                    branch: base.clone(),
                    login,
                };
                forge.apply_setting(repo, &allow).await?;
            }
            return Ok(());
        }
        StepKind::ProtectRelease => SettingFix::ProtectBranch(s.detail.clone().unwrap_or_default()),
        StepKind::Labels => {
            let held = forge.repo_labels(repo).await?;
            let names: Vec<String> = held.into_iter().map(|l| l.spec.name).collect();
            for name in missing_labels(&names, profile) {
                if let Some(spec) = profile.labels.iter().find(|l| l.name == name) {
                    forge.put_repo_label(repo, None, spec).await?;
                }
            }
            return Ok(());
        }
        StepKind::LockBase => {
            forge
                .apply_setting(repo, &SettingFix::ForbidForcePush(base.clone()))
                .await?;
            SettingFix::ForbidDirectPush(base)
        }
    };
    forge.apply_setting(repo, &setting).await
}

/// [`StepKind::CiWorkflow`]: the workflow as a commit on the base branch, or as a pull request
/// into it where the plan found the base locked or the forge refused the commit (a rule the plan
/// could not read). Done in both cases; [`StepResult::pull`] tells which.
async fn file_step(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    profile: &SetupProfile,
    s: &Step,
) -> StepResult {
    let step = s.kind;
    let branch = &profile.base_branch;
    let legacy;
    let file = if let Some(file) = &s.file {
        file
    } else {
        let runner = gate_runner(forge, kind, repo, profile.runner_label.as_deref()).await;
        legacy = legacy_file(kind, branch, &profile.gate_check, &runner);
        &legacy
    };
    if !s.via_pull {
        let message = if step == StepKind::CiWorkflow {
            "Add the Gitoodo gate workflow"
        } else {
            "Add repository test guidance"
        };
        match forge
            .put_repo_file(repo, &file.path, branch, &file.content, message)
            .await
        {
            Ok(()) => return done(step),
            Err(ForgeError::Forbidden { .. }) => {}
            Err(err) => return failed(kind, step, &err),
        }
    }
    match propose_file(forge, repo, branch, file, step).await {
        Ok(pull) => StepResult {
            pull: Some(pull),
            ..done(step)
        },
        Err(err) => failed(kind, step, &err),
    }
}

/// The forge page where `step` can be done by hand when the API could not do it: the
/// repository settings, its branch rules, labels, collaborators or CI settings. `None` for the
/// steps that happen outside the repository's settings.
#[must_use]
pub fn manual_url(forge: ForgeKind, repo: &Repo, step: StepKind) -> Option<String> {
    let base = repo.html_url.trim_end_matches('/');
    if base.is_empty() {
        return None;
    }
    let page = |gitea: &str, github: &str, gitlab: &str| {
        let path = match forge {
            ForgeKind::Gitea => gitea,
            ForgeKind::GitHub => github,
            ForgeKind::GitLab => gitlab,
        };
        format!("{base}{path}")
    };
    Some(match step {
        StepKind::CreateRepo
        | StepKind::LocalCopy
        | StepKind::Activate
        | StepKind::TestGuidance => return None,
        StepKind::MergeStyle | StepKind::DeleteBranchAfterMerge => {
            page("/settings", "/settings", "/-/settings/merge_requests")
        }
        StepKind::RequireGateCheck
        | StepKind::ProtectBase
        | StepKind::LockBase
        | StepKind::ProtectRelease
        | StepKind::MergeAccess => crate::merge_block::settings_url(forge, base, None),
        StepKind::Labels => page("/labels", "/labels", "/-/labels"),
        StepKind::CiWorkflow => page("/settings", "/settings/actions", "/-/settings/ci_cd"),
        StepKind::WorkerAccess => page(
            "/settings/collaboration",
            "/settings/access",
            "/-/project_members",
        ),
    })
}

/// The forge page for a step the plan leaves out for `reason`, where a person can change what
/// stands in the way: a setting the forge's API cannot change or the token may not read, a
/// repository without CI, a forge without a runner.
fn skip_url(forge: ForgeKind, repo: &Repo, kind: StepKind, reason: &str) -> Option<String> {
    match reason {
        "unsupported" | "denied" => manual_url(forge, repo, kind),
        "no-ci" if kind == StepKind::CiWorkflow => manual_url(forge, repo, kind),
        "no-runner" if kind == StepKind::CiWorkflow && forge == ForgeKind::Gitea => {
            manual_url(forge, repo, kind).map(|settings| format!("{settings}/actions/runners"))
        }
        _ => None,
    }
}

fn skipped_result(kind: StepKind, reason: &'static str) -> StepResult {
    StepResult {
        kind,
        done: false,
        error: None,
        missing_permission: None,
        message: None,
        skipped: Some(reason),
        pull: None,
        settings_url: None,
    }
}

fn done(kind: StepKind) -> StepResult {
    StepResult {
        kind,
        done: true,
        error: None,
        missing_permission: None,
        message: None,
        skipped: None,
        pull: None,
        settings_url: None,
    }
}

fn failed(forge: ForgeKind, kind: StepKind, err: &ForgeError) -> StepResult {
    let lacking = matches!(err, ForgeError::Forbidden { .. } | ForgeError::Unauthorized);
    let missing_permission = lacking.then(|| match err {
        ForgeError::Forbidden {
            missing_scope: Some(scope),
        } => scope.clone(),
        _ => permission(forge, kind).to_owned(),
    });
    StepResult {
        kind,
        done: false,
        error: Some(err.category().to_owned()),
        missing_permission,
        message: None,
        skipped: None,
        pull: None,
        settings_url: None,
    }
}

/// The readiness profile that matches `profile` (same base branch, merge style and labels).
#[must_use]
pub fn readiness_profile(profile: &SetupProfile) -> ReadinessProfile {
    ReadinessProfile {
        base_branch: profile.base_branch.clone(),
        merge_method: profile.merge_method,
        labels: profile.labels.clone(),
        merge_login: None,
        own_login: None,
        review_required: false,
        runner_label: profile.runner_label.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::maintenance::RepoLabel;
    use crate::forge::settings::{BranchRules, RepoSettings};
    use crate::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, MergeOptions, User};
    use async_trait::async_trait;
    use std::sync::Mutex;

    /// A forge with mutable state that records every write.
    struct Fake {
        state: Mutex<State>,
        calls: Mutex<Vec<String>>,
        deny: Option<&'static str>,
        no_files: bool,
    }

    #[derive(Clone)]
    struct State {
        exists: bool,
        default_branch: String,
        methods: Vec<MergeMethod>,
        delete: bool,
        protected: Vec<String>,
        checks: bool,
        labels: Vec<String>,
        files: Vec<String>,
        read_tree: bool,
        forgejo: bool,
        ci: Option<bool>,
        custom_ci_config: bool,
        /// Logins that may write (the merge account once access is given).
        writers: Vec<String>,
        /// The base branch's merge allowlist, when the rule limits who may merge.
        allowlist: Option<Vec<String>>,
        /// Protected branches nobody may push to directly.
        locked: Vec<String>,
        /// The runners the forge lists.
        runners: CiRunners,
        /// The files written, in order.
        written: Vec<String>,
        /// Branches the forge does not have.
        missing: Vec<String>,
        /// Branches whose head read fails with this status (403 is a missing permission).
        head_errors: Vec<(String, u16)>,
        /// The token may not read the repository's settings.
        settings_denied: bool,
        /// The default branch the forge names from the second settings read on.
        next_default: Option<String>,
        /// Pull requests the forge lists (open ones and merged ones).
        pulls: Vec<crate::forge::branches::BranchPull>,
    }

    fn bare() -> State {
        State {
            exists: true,
            default_branch: "main".into(),
            missing: vec![],
            head_errors: vec![],
            settings_denied: false,
            next_default: None,
            methods: vec![MergeMethod::Merge],
            delete: false,
            protected: vec![],
            checks: false,
            labels: vec![],
            files: vec![],
            read_tree: false,
            forgejo: false,
            ci: Some(true),
            custom_ci_config: false,
            writers: vec![],
            allowlist: None,
            locked: vec![],
            runners: runners(&[(&["ubuntu-latest"], true)], true),
            written: vec![],
            pulls: vec![],
        }
    }

    /// Runners with their labels and whether each is online; `complete` as the forge says.
    fn runners(list: &[(&[&str], bool)], complete: bool) -> CiRunners {
        CiRunners {
            runners: list
                .iter()
                .map(|(labels, online)| crate::forge::settings::CiRunner {
                    labels: labels.iter().map(|l| (*l).to_owned()).collect(),
                    online: *online,
                })
                .collect(),
            complete,
        }
    }

    fn fake(state: State) -> Fake {
        Fake {
            state: Mutex::new(state),
            calls: Mutex::default(),
            deny: None,
            no_files: false,
        }
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://x/o/r".into(),
        }
    }

    fn spec(name: &str) -> LabelSpec {
        LabelSpec {
            name: name.into(),
            color: "ffffff".into(),
            description: String::new(),
        }
    }

    fn profile() -> SetupProfile {
        SetupProfile::recommended("dev", Some("main"), vec![spec("ready"), spec("blocked")])
    }

    #[tokio::test]
    async fn setup_protects_the_integration_branch_and_preserves_the_forge_default() {
        let fake = fake(bare());
        let mut profile = SetupProfile::recommended("dev", None, vec![]);
        profile.ci_workflow = false;
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile)
            .await
            .unwrap();
        assert_eq!(fake.state.lock().unwrap().default_branch, "main");
        assert!(
            results
                .iter()
                .any(|r| r.kind == StepKind::ProtectBase && r.done)
        );
        assert_eq!(fake.state.lock().unwrap().protected, ["dev"]);
    }

    #[tokio::test]
    async fn readiness_protects_the_integration_branch_and_preserves_the_forge_default() {
        use crate::readiness::{ItemId, fix};
        let fake = fake(bare());
        let profile = readiness_profile(&profile());
        fix(
            &fake,
            ForgeKind::Gitea,
            "o/r",
            ItemId::TargetBranch,
            &profile,
        )
        .await
        .unwrap();
        fix(
            &fake,
            ForgeKind::Gitea,
            "o/r",
            ItemId::BranchProtection,
            &profile,
        )
        .await
        .unwrap();
        assert_eq!(fake.state.lock().unwrap().default_branch, "main");
        assert_eq!(fake.state.lock().unwrap().protected, ["dev"]);
    }

    fn target() -> Target {
        Target {
            full_name: "o/r".into(),
            create: Some(NewRepo {
                owner: Some("o".into()),
                name: "r".into(),
                private: true,
                default_branch: "dev".into(),
                init: true,
            }),
        }
    }

    impl Fake {
        fn log(&self, what: String) -> Result<(), ForgeError> {
            // `deny` names one write or several, separated by `|`.
            let word = what.split(' ').next().unwrap_or("");
            if self.deny.is_some_and(|d| d.split('|').any(|w| w == word)) {
                return Err(ForgeError::Forbidden {
                    missing_scope: None,
                });
            }
            self.calls.lock().unwrap().push(what);
            Ok(())
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl ForgeAdapter for Fake {
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(if self.state.lock().unwrap().exists {
                vec![repo()]
            } else {
                vec![]
            })
        }
        async fn create_repo(&self, new: &NewRepo) -> Result<Repo, ForgeError> {
            self.log(format!("create {}", new.name))?;
            self.state.lock().unwrap().exists = true;
            Ok(repo())
        }
        async fn branch_head(&self, _: &Repo, branch: &str) -> Result<Option<String>, ForgeError> {
            let s = self.state.lock().unwrap();
            if let Some((_, status)) = s.head_errors.iter().find(|(b, _)| b == branch) {
                return Err(if *status == 403 {
                    ForgeError::Forbidden {
                        missing_scope: None,
                    }
                } else {
                    ForgeError::server(*status)
                });
            }
            Ok((!s.missing.iter().any(|m| m == branch)).then(|| "abc".to_owned()))
        }
        async fn repo_settings(&self, _: &Repo) -> Result<RepoSettings, ForgeError> {
            let mut s = self.state.lock().unwrap();
            if s.settings_denied {
                return Err(ForgeError::Forbidden {
                    missing_scope: None,
                });
            }
            let named = s.default_branch.clone();
            if let Some(next) = s.next_default.take() {
                s.default_branch = next;
            }
            Ok(RepoSettings {
                default_branch: Some(named),
                delete_branch_after_merge: Some(s.delete),
                can_admin: Some(true),
                ci_enabled: s.ci,
                custom_ci_config: s.custom_ci_config,
                ..RepoSettings::default()
            })
        }
        async fn branch_rules(&self, _: &Repo, branch: &str) -> Result<BranchRules, ForgeError> {
            let s = self.state.lock().unwrap();
            Ok(BranchRules {
                protected: s.protected.iter().any(|b| b == branch),
                direct_push: s.protected.iter().any(|b| b == branch).then(|| {
                    if s.locked.iter().any(|b| b == branch) {
                        Pushers::Nobody
                    } else {
                        Pushers::Writers
                    }
                }),
                required_checks: Some(s.checks),
                merge_allowlist: s.allowlist.clone(),
                ..BranchRules::default()
            })
        }
        async fn merge_options(&self, _: &Repo) -> Result<MergeOptions, ForgeError> {
            Ok(MergeOptions {
                methods: self.state.lock().unwrap().methods.clone(),
                auto_merge: false,
                linear: false,
            })
        }
        async fn repo_labels(&self, _: &Repo) -> Result<Vec<RepoLabel>, ForgeError> {
            Ok(self
                .state
                .lock()
                .unwrap()
                .labels
                .iter()
                .enumerate()
                .map(|(i, n)| RepoLabel {
                    id: i as u64,
                    spec: spec(n),
                })
                .collect())
        }
        async fn put_repo_label(
            &self,
            _: &Repo,
            _: Option<&RepoLabel>,
            label: &LabelSpec,
        ) -> Result<(), ForgeError> {
            self.log(format!("label {}", label.name))?;
            self.state.lock().unwrap().labels.push(label.name.clone());
            Ok(())
        }
        async fn apply_setting(&self, _: &Repo, fix: &SettingFix) -> Result<(), ForgeError> {
            let mut s = self.state.lock().unwrap();
            let (word, text) = match fix {
                SettingFix::AllowMergeMethod(m) => {
                    s.methods.push(*m);
                    ("merge-style", String::new())
                }
                SettingFix::DeleteBranchAfterMerge(_) => {
                    s.delete = true;
                    ("delete-branch", String::new())
                }
                SettingFix::ProtectBranch(b) => {
                    s.protected.push(b.clone());
                    // A new rule lets nobody push, as on the real forges.
                    s.locked.push(b.clone());
                    ("protect", b.clone())
                }
                SettingFix::ForbidDirectPush(b) => {
                    s.locked.push(b.clone());
                    ("forbid-direct-push", b.clone())
                }
                SettingFix::AllowDirectPushBy { branch, login } => {
                    s.locked.retain(|b| b != branch);
                    ("allow-push", login.clone())
                }
                SettingFix::RemoveRequiredChecks { contexts, .. } => {
                    s.checks = false;
                    ("remove-checks", contexts.join(","))
                }
                SettingFix::AllowMerge { login, .. } => {
                    if let Some(list) = s.allowlist.as_mut()
                        && !list.iter().any(|l| l.eq_ignore_ascii_case(login))
                    {
                        list.push(login.clone());
                    }
                    ("allow-merge", login.clone())
                }
                SettingFix::RequireCheck { context, .. } => {
                    s.checks = true;
                    ("require-check", context.clone())
                }
                SettingFix::AddRequiredCheck { context, .. } => ("add-check", context.clone()),
                SettingFix::ForbidForcePush(b) => ("forbid-force-push", b.clone()),
            };
            drop(s);
            self.log(format!("{word} {text}"))
        }
        async fn ci_runners(&self, _: &Repo) -> Result<CiRunners, ForgeError> {
            Ok(self.state.lock().unwrap().runners.clone())
        }
        async fn is_forgejo(&self) -> Result<bool, ForgeError> {
            Ok(self.state.lock().unwrap().forgejo)
        }
        async fn repo_file_exists(
            &self,
            _: &Repo,
            path: &str,
            _: &str,
        ) -> Result<bool, ForgeError> {
            if self.no_files {
                return Err(ForgeError::Rejected {
                    status: 501,
                    message: "no".into(),
                });
            }
            Ok(self.state.lock().unwrap().files.iter().any(|f| f == path))
        }
        async fn context_root_entries(
            &self,
            _: &Repo,
            _: &str,
        ) -> Result<Vec<crate::forge::release::RepoEntry>, ForgeError> {
            let state = self.state.lock().unwrap();
            if !state.read_tree {
                return Err(ForgeError::Rejected {
                    status: 501,
                    message: "no tree".into(),
                });
            }
            let mut entries = Vec::new();
            for path in &state.files {
                let (name, dir) = path
                    .split_once('/')
                    .map_or((path.as_str(), false), |(root, _)| (root, true));
                let entry = crate::forge::release::RepoEntry {
                    name: name.into(),
                    dir,
                    link: false,
                };
                if !entries.contains(&entry) {
                    entries.push(entry);
                }
            }
            Ok(entries)
        }
        async fn directory_entries(
            &self,
            _: &Repo,
            _: &str,
            path: &str,
        ) -> Result<Vec<crate::forge::release::RepoEntry>, ForgeError> {
            let prefix = format!("{path}/");
            Ok(self
                .state
                .lock()
                .unwrap()
                .files
                .iter()
                .filter_map(|file| {
                    let name = file.strip_prefix(&prefix)?;
                    Some(crate::forge::release::RepoEntry {
                        name: name.into(),
                        dir: false,
                        link: false,
                    })
                })
                .collect())
        }
        async fn file_at(
            &self,
            _: &Repo,
            path: &str,
            _: &str,
        ) -> Result<Option<crate::forge::release::RepoFile>, ForgeError> {
            let state = self.state.lock().unwrap();
            Ok(state
                .files
                .iter()
                .rev()
                .zip(state.written.iter().rev())
                .find_map(|(name, content)| {
                    (name == path).then(|| crate::forge::release::RepoFile {
                        content: content.clone(),
                        sha: "blob".into(),
                    })
                }))
        }
        async fn put_repo_file(
            &self,
            _: &Repo,
            path: &str,
            branch: &str,
            content: &str,
            _: &str,
        ) -> Result<(), ForgeError> {
            for placeholder in ["{{check}}", "{{branch}}", "{{runner}}", "{{checks}}"] {
                assert!(
                    !content.contains(placeholder),
                    "template placeholders left: {content}"
                );
            }
            // A branch nobody may push to refuses the file, Gitoodo's own write included.
            if self
                .state
                .lock()
                .unwrap()
                .locked
                .iter()
                .any(|b| b == branch)
            {
                return Err(ForgeError::Forbidden {
                    missing_scope: None,
                });
            }
            self.log(format!("file {path}"))?;
            self.state.lock().unwrap().written.push(content.to_owned());
            self.state.lock().unwrap().files.push(path.to_owned());
            Ok(())
        }
        async fn commit_file(
            &self,
            _: &Repo,
            commit: &crate::forge::release::FileCommit,
        ) -> Result<(), ForgeError> {
            assert_ne!(commit.branch, commit.base, "never on the base");
            assert_eq!(commit.base_commit, "abc");
            self.log(format!("commit {} {}", commit.branch, commit.path))?;
            self.state
                .lock()
                .unwrap()
                .written
                .push(commit.content.clone());
            Ok(())
        }
        async fn open_pull(
            &self,
            _: &Repo,
            new: &crate::model::NewPull,
        ) -> Result<Issue, ForgeError> {
            self.log(format!("pull {} {}", new.head, new.base))?;
            let mut s = self.state.lock().unwrap();
            let number = 40 + s.pulls.len() as u64;
            let url = format!("http://x/o/r/pulls/{number}");
            s.pulls.push(crate::forge::branches::BranchPull {
                branch: new.head.clone(),
                number,
                url: url.clone(),
                state: crate::forge::branches::PullOpen::Open,
                head: None,
                base: Some(new.base.clone()),
            });
            Ok(Issue {
                repo: "o/r".into(),
                number,
                kind: IssueKind::Pull,
                title: new.title.clone(),
                body: new.body.clone(),
                labels: vec![],
                assignees: vec![],
                author: String::new(),
                last_commenter: None,
                comments: 0,
                open: true,
                updated_at: time::OffsetDateTime::UNIX_EPOCH,
                html_url: url,
            })
        }
        async fn branch_pulls(
            &self,
            _: &Repo,
        ) -> Result<Vec<crate::forge::branches::BranchPull>, ForgeError> {
            Ok(self.state.lock().unwrap().pulls.clone())
        }
        async fn current_user(&self) -> Result<User, ForgeError> {
            unreachable!()
        }
        async fn user_permission(
            &self,
            _: &Repo,
            login: &str,
        ) -> Result<crate::orchestration::trust::Permission, ForgeError> {
            use crate::orchestration::trust::Permission;
            Ok(
                if self
                    .state
                    .lock()
                    .unwrap()
                    .writers
                    .iter()
                    .any(|w| w == login)
                {
                    Permission::Write
                } else {
                    Permission::Read
                },
            )
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(vec![])
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            unreachable!()
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            unreachable!()
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            unreachable!()
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            _: &str,
        ) -> Result<Comment, ForgeError> {
            unreachable!()
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            unreachable!()
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<LabelCount>, ForgeError> {
            unreachable!()
        }
    }

    fn kinds(plan: &Plan) -> Vec<StepKind> {
        plan.steps.iter().map(|s| s.kind).collect()
    }

    const ALL: [ForgeKind; 3] = [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab];

    #[tokio::test]
    async fn a_missing_repo_is_one_create_step_without_further_reads() {
        for forge in ALL {
            let fake = fake(State {
                exists: false,
                ..bare()
            });
            let plan = plan(&fake, forge, &target(), &profile()).await.unwrap();
            assert_eq!(
                (plan.repo_exists, kinds(&plan)),
                (false, vec![StepKind::CreateRepo])
            );
            let none = Target {
                create: None,
                ..target()
            };
            assert!(matches!(
                super::plan(&fake, forge, &none, &profile()).await,
                Err(ForgeError::NotFound)
            ));
        }
    }

    #[tokio::test]
    async fn a_bare_repo_gets_every_step_in_order_and_the_workflow_of_its_forge() {
        for (forge, path, context) in [
            (
                ForgeKind::Gitea,
                ".forgejo/workflows/gate.yml",
                "gate / gate (pull_request)",
            ),
            (ForgeKind::GitHub, ".github/workflows/gate.yml", "gate"),
            (ForgeKind::GitLab, ".gitlab-ci.yml", "gate"),
        ] {
            let fake = fake(bare());
            let plan = plan(&fake, forge, &target(), &profile()).await.unwrap();
            // The workflow comes before the check that needs it and before the rule that
            // refuses every push, Gitoodo's own file write included.
            assert_eq!(
                kinds(&plan),
                vec![
                    StepKind::MergeStyle,
                    StepKind::DeleteBranchAfterMerge,
                    StepKind::Labels,
                    StepKind::CiWorkflow,
                    StepKind::RequireGateCheck,
                    StepKind::ProtectBase,
                    StepKind::ProtectRelease,
                ],
                "{forge:?}"
            );
            let results = apply(&fake, forge, &target(), &profile()).await.unwrap();
            assert!(results.iter().all(|r| r.done), "{results:?}");
            assert_eq!(
                fake.calls(),
                vec![
                    "merge-style ".to_owned(),
                    "delete-branch ".to_owned(),
                    "label ready".to_owned(),
                    "label blocked".to_owned(),
                    format!("file {path}"),
                    format!("require-check {context}"),
                    "protect dev".to_owned(),
                    "protect main".to_owned(),
                ],
                "{forge:?}"
            );
        }
    }

    /// The Forgejo/Gitea workflow runs on a runner the forge lists and fetches the commit
    /// with git alone: a hosted label no runner carries never starts, and an action download
    /// fails on runners without access to the action's home.
    #[tokio::test]
    async fn the_gitea_workflow_runs_on_a_listed_runner_without_action_downloads() {
        let fake = fake(State {
            runners: runners(
                &[
                    (&["nas-export"], true),
                    (&["nas-gate", "nas-gate-light"], true),
                ],
                true,
            ),
            ..bare()
        });
        let p = plan(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        let step = p
            .steps
            .iter()
            .find(|s| s.kind == StepKind::CiWorkflow)
            .unwrap();
        assert_eq!(
            step.detail.as_deref(),
            Some(".forgejo/workflows/gate.yml (nas-gate)")
        );
        apply(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        let written = fake.state.lock().unwrap().written.clone();
        assert_eq!(written.len(), 1);
        assert!(written[0].contains("runs-on: nas-gate\n"), "{}", written[0]);
        assert!(!written[0].contains("uses:"), "{}", written[0]);
        assert!(written[0].contains("git fetch"), "{}", written[0]);
    }

    /// No runner carries a usable label, so a written workflow would never start: the check
    /// is not required, and both skips say why.
    #[tokio::test]
    async fn without_a_runner_no_workflow_is_written_and_no_check_required() {
        let fake = fake(State {
            runners: runners(&[(&["nas-gate"], false)], true),
            ..bare()
        });
        let p = plan(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        assert!(!kinds(&p).contains(&StepKind::CiWorkflow));
        assert!(!kinds(&p).contains(&StepKind::RequireGateCheck));
        assert_eq!(
            p.skipped,
            vec![
                Skipped {
                    url: Some("http://x/o/r/settings/actions/runners".into()),
                    ..Skipped::new(StepKind::CiWorkflow, "no-runner")
                },
                Skipped::new(StepKind::RequireGateCheck, "no-runner"),
            ]
        );
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        assert!(!fake.calls().iter().any(|c| c.starts_with("require-check")));
        assert!(!fake.calls().iter().any(|c| c.starts_with("file")));
        let gate = results
            .iter()
            .find(|r| r.kind == StepKind::RequireGateCheck)
            .unwrap();
        assert_eq!((gate.done, gate.skipped), (false, Some("no-runner")));
        // A skip is no failure: the repository is still set up.
        assert!(results.iter().all(StepResult::fine), "{results:?}");
    }

    /// A runner list the token cannot read in full is no proof that none exists: the
    /// workflow is written on the default label, but the check stays optional.
    #[tokio::test]
    async fn an_unverified_runner_writes_the_workflow_but_requires_no_check() {
        let fake = fake(State {
            runners: runners(&[], false),
            ..bare()
        });
        let p = plan(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        assert!(kinds(&p).contains(&StepKind::CiWorkflow));
        assert!(!kinds(&p).contains(&StepKind::RequireGateCheck));
        assert!(
            p.skipped
                .contains(&Skipped::new(StepKind::RequireGateCheck, "unverified"))
        );
        // A configured label is trusted where the list is incomplete.
        let configured = SetupProfile {
            runner_label: Some("lab-ubu".into()),
            ..profile()
        };
        apply(&fake, ForgeKind::Gitea, &target(), &configured)
            .await
            .unwrap();
        assert!(
            fake.calls()
                .contains(&"require-check gate / gate (pull_request)".to_owned())
        );
        let written = fake.state.lock().unwrap().written.clone();
        assert!(written[0].contains("runs-on: lab-ubu\n"), "{}", written[0]);
    }

    /// The check is only required once its workflow was written in the same run: neither the
    /// commit nor the pull request it falls back to went through.
    #[tokio::test]
    async fn a_failed_workflow_leaves_the_check_out_of_the_rule() {
        for forge in ALL {
            let mut fake = fake(bare());
            fake.deny = Some("file|commit");
            let results = apply(&fake, forge, &target(), &profile()).await.unwrap();
            let gate = results
                .iter()
                .find(|r| r.kind == StepKind::RequireGateCheck)
                .unwrap();
            assert_eq!(
                (gate.done, gate.skipped),
                (false, Some("workflow-failed")),
                "{forge:?}"
            );
            assert!(
                !fake.calls().iter().any(|c| c.starts_with("require-check")),
                "{forge:?}"
            );
            // The rule itself is still created.
            assert!(
                fake.calls().contains(&"protect dev".to_owned()),
                "{forge:?}"
            );
        }
    }

    /// Dataport (2026-11-30): the rule let every writer push to the base branch. An existing
    /// rule is locked on Forgejo/Gitea; elsewhere the setup says it cannot.
    #[tokio::test]
    async fn an_open_base_rule_is_locked_where_the_forge_allows() {
        let open = || State {
            protected: vec!["dev".into()],
            files: vec![
                ".forgejo/workflows/gate.yml".into(),
                ".github/workflows/gate.yml".into(),
                ".gitlab-ci.yml".into(),
            ],
            ..bare()
        };
        let gitea = fake(open());
        let p = plan(&gitea, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        assert!(kinds(&p).contains(&StepKind::LockBase));
        apply(&gitea, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        let calls = gitea.calls();
        let at = |c: &str| calls.iter().position(|x| x == c).unwrap();
        assert_eq!(
            at("forbid-direct-push dev"),
            at("forbid-force-push dev") + 1
        );
        let again = plan(&gitea, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        assert!(!kinds(&again).contains(&StepKind::LockBase));
        for forge in [ForgeKind::GitHub, ForgeKind::GitLab] {
            let p = plan(&fake(open()), forge, &target(), &profile())
                .await
                .unwrap();
            assert!(!kinds(&p).contains(&StepKind::LockBase), "{forge:?}");
            assert!(
                p.skipped
                    .iter()
                    .any(|s| s.kind == StepKind::LockBase && s.reason == "unsupported"),
                "{forge:?}"
            );
        }
    }

    #[test]
    fn the_runner_is_picked_from_what_the_forge_lists() {
        let none: &[&str] = &[];
        // The runners listed (labels, online), whether the list is complete, the configured
        // label, and the pick.
        type Case<'a> = (&'a [(&'a [&'a str], bool)], bool, Option<&'a str>, Runner);
        let cases: [Case<'_>; 9] = [
            (
                &[
                    (&["ubuntu-22.04", "nas-gate"], true),
                    (&["ubuntu-latest"], true),
                ],
                true,
                None,
                Runner::Found("ubuntu-latest".into()),
            ),
            (
                &[(&["lab-win", "windows"], true), (&["nas-gate"], true)],
                true,
                None,
                Runner::Found("nas-gate".into()),
            ),
            (
                &[(&["docker"], true), (&["ubuntu-24.04"], true)],
                true,
                None,
                Runner::Found("ubuntu-24.04".into()),
            ),
            (&[(&["nas-gate"], false)], true, None, Runner::Missing),
            (&[(none, true)], true, None, Runner::Missing),
            (
                &[],
                false,
                None,
                Runner::Unverified(DEFAULT_RUNNER_LABEL.into()),
            ),
            (
                &[(&["nas-gate"], true)],
                true,
                Some("lab-ubu"),
                Runner::Missing,
            ),
            (
                &[(&["nas-gate"], true)],
                false,
                Some("lab-ubu"),
                Runner::Configured("lab-ubu".into()),
            ),
            (
                &[(&["lab-ubu"], true)],
                true,
                Some("lab-ubu"),
                Runner::Found("lab-ubu".into()),
            ),
        ];
        for (list, complete, configured, want) in cases {
            assert_eq!(
                pick_runner(&runners(list, complete), configured),
                want,
                "{list:?} {configured:?}"
            );
        }
    }

    #[tokio::test]
    async fn applying_twice_changes_nothing_the_second_time() {
        for forge in ALL {
            let fake = fake(bare());
            apply(&fake, forge, &target(), &profile()).await.unwrap();
            let before = fake.calls().len();
            assert!(
                plan(&fake, forge, &target(), &profile())
                    .await
                    .unwrap()
                    .steps
                    .is_empty()
            );
            assert!(
                apply(&fake, forge, &target(), &profile())
                    .await
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(fake.calls().len(), before, "{forge:?}");
        }
    }

    #[tokio::test]
    async fn only_the_missing_parts_are_planned() {
        let fake = fake(State {
            default_branch: "dev".into(),
            methods: vec![MergeMethod::Squash],
            delete: true,
            protected: vec!["dev".into()],
            checks: true,
            labels: vec!["Ready".into()],
            files: vec![".forgejo/workflows/gate.yml".into()],
            ..bare()
        });
        let plan = plan(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        // The rule exists but lets every writer push: it is locked as well.
        assert_eq!(
            kinds(&plan),
            vec![
                StepKind::Labels,
                StepKind::LockBase,
                StepKind::ProtectRelease
            ]
        );
        assert_eq!(plan.steps[0].detail.as_deref(), Some("blocked"));
    }

    fn profile_for(base: &str, release: Option<&str>) -> SetupProfile {
        SetupProfile::recommended(base, release, vec![spec("ready"), spec("blocked")])
    }

    fn only_these(calls: &[String]) -> Vec<&str> {
        calls
            .iter()
            .map(String::as_str)
            .filter(|c| c.starts_with("protect") || c.starts_with("default"))
            .collect()
    }

    /// Only `main`: it is the target (the forge's default), it is protected where it is and
    /// nothing moves the default branch (#2714).
    #[tokio::test]
    async fn a_repo_with_only_main_protects_main_and_keeps_it_the_default() {
        let fake = fake(bare());
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile_for("", None))
            .await
            .unwrap();
        assert!(results.iter().all(|r| r.done), "{results:?}");
        assert_eq!(only_these(&fake.calls()), ["protect main"]);
        assert_eq!(fake.state.lock().unwrap().default_branch, "main");
    }

    /// `develop` is the target while `main` stays the default and the release branch: both are
    /// protected, the default branch is untouched.
    #[tokio::test]
    async fn develop_and_main_protect_both_and_leave_the_default_alone() {
        let fake = fake(bare());
        let results = apply(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &profile_for("develop", Some("main")),
        )
        .await
        .unwrap();
        assert!(results.iter().all(|r| r.done), "{results:?}");
        assert_eq!(
            only_these(&fake.calls()),
            ["protect develop", "protect main"]
        );
        assert_eq!(fake.state.lock().unwrap().default_branch, "main");
    }

    /// A configured target branch the forge does not have: nothing is protected or required for
    /// it and nothing is switched to make it fit.
    #[tokio::test]
    async fn a_missing_target_branch_plans_nothing_for_it() {
        let fake = fake(State {
            missing: vec!["gone".into()],
            ..bare()
        });
        let plan = plan(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &profile_for("gone", None),
        )
        .await
        .unwrap();
        let kinds = kinds(&plan);
        for kind in [
            StepKind::ProtectBase,
            StepKind::RequireGateCheck,
            StepKind::CiWorkflow,
            StepKind::LockBase,
        ] {
            assert!(!kinds.contains(&kind), "{kinds:?}");
        }
        let results = apply(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &profile_for("gone", None),
        )
        .await
        .unwrap();
        assert!(results.iter().all(StepResult::fine), "{results:?}");
        assert_eq!(only_these(&fake.calls()), Vec::<&str>::new());
    }

    /// A release branch whose read fails is not taken as existing: a missing permission skips
    /// its protection as `denied`, any other failure fails the plan like the other reads.
    #[tokio::test]
    async fn an_unreadable_release_branch_is_not_protected_blindly() {
        let denied = fake(State {
            head_errors: vec![("main".into(), 403)],
            ..bare()
        });
        let planned = plan(
            &denied,
            ForgeKind::Gitea,
            &target(),
            &profile_for("dev", Some("main")),
        )
        .await
        .unwrap();
        assert!(
            !kinds(&planned).contains(&StepKind::ProtectRelease),
            "{planned:?}"
        );
        assert!(
            planned
                .skipped
                .iter()
                .any(|s| s.kind == StepKind::ProtectRelease && s.reason == "denied")
        );
        let broken = fake(State {
            head_errors: vec![("main".into(), 502)],
            ..bare()
        });
        let failed = plan(
            &broken,
            ForgeKind::Gitea,
            &target(),
            &profile_for("dev", Some("main")),
        )
        .await;
        assert!(
            matches!(failed, Err(ForgeError::Server { status: 502, .. })),
            "{failed:?}"
        );
    }

    /// A release branch that does not exist yet is named as skipped, not dropped silently.
    #[tokio::test]
    async fn a_missing_release_branch_is_skipped_with_its_reason() {
        let fake = fake(State {
            missing: vec!["main".into()],
            ..bare()
        });
        let profile = profile_for("dev", Some("main"));
        let plan = plan(&fake, ForgeKind::Gitea, &target(), &profile)
            .await
            .unwrap();
        assert!(
            !kinds(&plan).contains(&StepKind::ProtectRelease),
            "{plan:?}"
        );
        assert!(
            plan.skipped
                .iter()
                .any(|s| s.kind == StepKind::ProtectRelease && s.reason == "no-branch")
        );
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile)
            .await
            .unwrap();
        assert!(
            results
                .iter()
                .any(|r| r.kind == StepKind::ProtectRelease && r.skipped == Some("no-branch"))
        );
        assert_eq!(only_these(&fake.calls()), ["protect dev"]);
    }

    /// The steps run on the target branch they were planned for, even when the forge's default
    /// branch moves while the setup runs.
    #[tokio::test]
    async fn the_steps_run_on_the_branch_they_were_planned_for() {
        let fake = fake(State {
            next_default: Some("dev".into()),
            ..bare()
        });
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile_for("", None))
            .await
            .unwrap();
        assert!(results.iter().all(|r| r.done), "{results:?}");
        assert_eq!(only_these(&fake.calls()), ["protect main"]);
    }

    /// Without the right to read the repository's settings the forge's default branch is
    /// unknown: the target branch is unreadable, not missing.
    #[tokio::test]
    async fn unreadable_settings_leave_the_target_branch_unreadable_not_missing() {
        use crate::readiness::{ItemId, Reason, State as Is, check};
        let fake = fake(State {
            settings_denied: true,
            ..bare()
        });
        let profile = ReadinessProfile {
            base_branch: String::new(),
            ..readiness_profile(&profile())
        };
        let items = check(&fake, ForgeKind::Gitea, "o/r", &profile)
            .await
            .unwrap();
        let branch = items.iter().find(|i| i.id == ItemId::TargetBranch).unwrap();
        assert_eq!(
            (branch.state, branch.reason),
            (Is::Unreadable, Some(Reason::Denied))
        );
    }

    #[tokio::test]
    async fn a_new_repo_is_created_then_planned_again() {
        let fake = fake(State {
            exists: false,
            ..bare()
        });
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        assert_eq!(results[0].kind, StepKind::CreateRepo);
        assert!(results.len() > 1 && results.iter().all(|r| r.done));
        assert_eq!(fake.calls()[0], "create r");
    }

    #[tokio::test]
    async fn baseline_setup_adds_stack_ci_and_guidance_after_creation_or_adoption() {
        for (kind, forgejo, manifest, path, text) in [
            (
                ForgeKind::GitHub,
                false,
                "package.json",
                ".github/workflows/ci.yml",
                "Node.js full",
            ),
            (
                ForgeKind::Gitea,
                true,
                "Cargo.toml",
                ".forgejo/workflows/ci.yml",
                "Rust full",
            ),
            (
                ForgeKind::Gitea,
                false,
                "pyproject.toml",
                ".gitea/workflows/ci.yml",
                "Python full",
            ),
            (
                ForgeKind::GitLab,
                false,
                "package.json",
                ".gitlab-ci.yml",
                "npm ci",
            ),
        ] {
            for exists in [false, true] {
                let forge = fake(State {
                    exists,
                    read_tree: true,
                    forgejo,
                    files: if exists {
                        vec![manifest.into()]
                    } else {
                        Vec::new()
                    },
                    ..bare()
                });
                let local = Local {
                    forge: &forge,
                    fills: true,
                    fail: false,
                    manifest: Some(manifest),
                };
                let local = (!exists).then_some(&local as &dyn LocalStep);
                let results = apply_with(&forge, kind, &target(), &profile(), local, None)
                    .await
                    .unwrap();
                assert!(
                    results.iter().all(|result| result.done),
                    "{kind:?}: {results:?}"
                );
                {
                    let state = forge.state.lock().unwrap();
                    assert!(state.files.iter().any(|file| file == path));
                    assert!(state.files.iter().any(|path| path == "AGENTS.md"));
                    assert!(state.written.iter().any(|file| file.contains(text)));
                    assert!(
                        state
                            .written
                            .iter()
                            .any(|file| file.contains("## Test strategy"))
                    );
                }
                let calls = forge.calls();
                let again = plan(&forge, kind, &target(), &profile()).await.unwrap();
                assert!(again.suggestions.is_empty());
                assert!(
                    apply(&forge, kind, &target(), &profile())
                        .await
                        .unwrap()
                        .is_empty()
                );
                assert_eq!(calls, forge.calls());
            }
        }
    }

    #[tokio::test]
    async fn baseline_setup_leaves_existing_ci_and_context_files_alone_on_every_run() {
        for (kind, existing, template, custom_ci_config) in [
            (
                ForgeKind::GitHub,
                ".github/workflows/release.yaml",
                ".github/workflows/ci.yml",
                false,
            ),
            (ForgeKind::GitLab, ".gitlab-ci.yml", ".gitlab-ci.yml", false),
            (
                ForgeKind::GitLab,
                "pipelines/checks.yml",
                ".gitlab-ci.yml",
                true,
            ),
        ] {
            let forge = fake(State {
                read_tree: true,
                custom_ci_config,
                files: vec!["pyproject.toml".into(), existing.into(), "CLAUDE.md".into()],
                ..bare()
            });
            for _ in 0..2 {
                let plan = plan(&forge, kind, &target(), &profile()).await.unwrap();
                let plan = serde_json::to_value(plan).unwrap();
                let suggestions = plan["suggestions"].as_array().expect("file suggestions");
                assert!(suggestions.iter().any(|file| file["path"] == template));
                assert!(suggestions.iter().any(|file| file["path"] == "CLAUDE.md"));
                apply(&forge, kind, &target(), &profile()).await.unwrap();
                assert!(forge.state.lock().unwrap().written.is_empty());
            }
        }
    }

    /// A local folder step that records into the fake forge's calls.
    struct Local<'a> {
        forge: &'a Fake,
        fills: bool,
        fail: bool,
        manifest: Option<&'a str>,
    }

    #[async_trait]
    impl LocalStep for Local<'_> {
        fn fills(&self) -> bool {
            self.fills
        }
        async fn run(&self, _: &Repo) -> Result<(), LocalFailure> {
            let what = if self.fills { "push" } else { "clone" };
            self.forge
                .calls
                .lock()
                .unwrap()
                .push(format!("local {what}"));
            if self.fail {
                return Err(LocalFailure {
                    code: "push_rejected".into(),
                    message: "rejected".into(),
                });
            }
            if let Some(manifest) = self.manifest {
                self.forge.state.lock().unwrap().files.push(manifest.into());
            }
            Ok(())
        }
    }

    fn result_kinds(results: &[StepResult]) -> Vec<StepKind> {
        results.iter().map(|r| r.kind).collect()
    }

    #[tokio::test]
    async fn a_folder_with_files_is_pushed_right_after_creating_and_before_the_steps() {
        let fake = fake(State {
            exists: false,
            ..bare()
        });
        let local = Local {
            forge: &fake,
            fills: true,
            fail: false,
            manifest: None,
        };
        let results = apply_with(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &profile(),
            Some(&local),
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            &result_kinds(&results)[..2],
            &[StepKind::CreateRepo, StepKind::LocalCopy]
        );
        assert!(results.iter().all(|r| r.done), "{results:?}");
        assert_eq!(&fake.calls()[..2], &["create r", "local push"]);
    }

    #[tokio::test]
    async fn a_failed_push_stops_before_the_steps_and_a_rerun_pushes_again() {
        let fake = fake(State {
            exists: false,
            ..bare()
        });
        let failing = Local {
            forge: &fake,
            fills: true,
            fail: true,
            manifest: None,
        };
        let results = apply_with(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &profile(),
            Some(&failing),
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            result_kinds(&results),
            vec![StepKind::CreateRepo, StepKind::LocalCopy]
        );
        assert_eq!(results[1].error.as_deref(), Some("push_rejected"));
        assert_eq!(results[1].message.as_deref(), Some("rejected"));
        assert_eq!(fake.calls(), vec!["create r", "local push"]);

        // The repo exists now: the rerun pushes again, then runs the steps.
        let working = Local {
            forge: &fake,
            fills: true,
            fail: false,
            manifest: None,
        };
        let results = apply_with(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &profile(),
            Some(&working),
            None,
        )
        .await
        .unwrap();
        assert_eq!(results[0].kind, StepKind::LocalCopy);
        assert!(results.len() > 1 && results.iter().all(|r| r.done));
        assert_eq!(fake.calls()[2], "local push");
    }

    #[tokio::test]
    async fn an_empty_folder_is_cloned_into_after_all_steps() {
        let fake = fake(State {
            exists: false,
            ..bare()
        });
        let local = Local {
            forge: &fake,
            fills: false,
            fail: false,
            manifest: None,
        };
        let results = apply_with(
            &fake,
            ForgeKind::GitHub,
            &target(),
            &profile(),
            Some(&local),
            None,
        )
        .await
        .unwrap();
        assert_eq!(results.last().map(|r| r.kind), Some(StepKind::LocalCopy));
        assert_eq!(fake.calls().last().map(String::as_str), Some("local clone"));
        assert!(results.iter().all(|r| r.done));
    }

    #[tokio::test]
    async fn ci_is_skipped_cleanly_where_there_is_none() {
        // The forge's CI settings are where CI is turned on.
        let no_ci = |settings: &str| {
            vec![
                Skipped {
                    url: Some(format!("http://x/o/r{settings}")),
                    ..Skipped::new(StepKind::CiWorkflow, "no-ci")
                },
                // Without a workflow nothing reports the gate check: it is not required either.
                Skipped::new(StepKind::RequireGateCheck, "no-workflow"),
            ]
        };
        let off = fake(State {
            ci: Some(false),
            ..bare()
        });
        let p = plan(&off, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        assert!(!kinds(&p).contains(&StepKind::CiWorkflow));
        assert!(!kinds(&p).contains(&StepKind::RequireGateCheck));
        assert_eq!(p.skipped, no_ci("/settings"));
        let mut no_files = fake(bare());
        no_files.no_files = true;
        let p = plan(&no_files, ForgeKind::GitLab, &target(), &profile())
            .await
            .unwrap();
        assert_eq!(p.skipped, no_ci("/-/settings/ci_cd"));
    }

    /// Dataport (2026-11-30): set up without the workflow, the rule required a check nothing
    /// reported, and every merge waited for it.
    #[tokio::test]
    async fn without_the_workflow_the_gate_check_is_not_required() {
        let wanted = SetupProfile {
            ci_workflow: false,
            ..profile()
        };
        for forge in ALL {
            let fake = fake(bare());
            let p = plan(&fake, forge, &target(), &wanted).await.unwrap();
            assert!(!kinds(&p).contains(&StepKind::CiWorkflow), "{forge:?}");
            assert!(
                !kinds(&p).contains(&StepKind::RequireGateCheck),
                "{forge:?}"
            );
            assert_eq!(
                p.skipped,
                vec![Skipped::new(StepKind::RequireGateCheck, "no-workflow")],
                "{forge:?}"
            );
            let results = apply(&fake, forge, &target(), &wanted).await.unwrap();
            assert!(
                !fake.calls().iter().any(|c| c.starts_with("require-check")),
                "{forge:?}"
            );
            let gate = results
                .iter()
                .find(|r| r.kind == StepKind::RequireGateCheck)
                .unwrap();
            assert_eq!(gate.skipped, Some("no-workflow"), "{forge:?}");
            assert!(results.iter().all(StepResult::fine), "{results:?}");
        }
        // A workflow already in the repository is enough to require its check.
        let has = fake(State {
            files: vec![".forgejo/workflows/gate.yml".into()],
            ..bare()
        });
        let p = plan(&has, ForgeKind::Gitea, &target(), &wanted)
            .await
            .unwrap();
        assert!(p.skipped.is_empty());
        assert!(kinds(&p).contains(&StepKind::RequireGateCheck));
    }

    #[tokio::test]
    async fn a_failing_step_names_the_permission_and_the_others_still_run() {
        for forge in ALL {
            let mut fake = fake(bare());
            fake.deny = Some("label");
            let results = apply(&fake, forge, &target(), &profile()).await.unwrap();
            let labels = results.iter().find(|r| r.kind == StepKind::Labels).unwrap();
            assert!(!labels.done);
            assert_eq!(labels.error.as_deref(), Some("forbidden"));
            assert_eq!(
                labels.missing_permission.as_deref(),
                Some(permission(forge, StepKind::Labels))
            );
            assert!(
                results.iter().filter(|r| r.done).count() >= 6,
                "{results:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_failing_create_stops_and_names_the_permission() {
        let mut fake = fake(State {
            exists: false,
            ..bare()
        });
        fake.deny = Some("create");
        let results = apply(&fake, ForgeKind::GitHub, &target(), &profile())
            .await
            .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].missing_permission.as_deref(),
            Some("repo scope, or Administration: write (organisation)")
        );
    }

    /// Gives access by recording the call; `Done` makes the login a writer on the fake forge.
    struct Grant<'a> {
        forge: &'a Fake,
        status: crate::forge::worker_setup::RepoStatus,
        detail: &'static str,
    }

    #[async_trait]
    impl GrantAccess for Grant<'_> {
        async fn grant(&self, repo: &str, login: &str) -> crate::forge::worker_setup::RepoResult {
            use crate::forge::worker_setup::{RepoResult, RepoStatus};
            self.forge
                .calls
                .lock()
                .unwrap()
                .push(format!("grant {repo} {login}"));
            if self.status == RepoStatus::Done {
                self.forge
                    .state
                    .lock()
                    .unwrap()
                    .writers
                    .push(login.to_owned());
            }
            RepoResult {
                repo: repo.to_owned(),
                status: self.status,
                detail: Some(self.detail.to_owned()),
            }
        }
    }

    fn granting(forge: &Fake) -> Grant<'_> {
        Grant {
            forge,
            status: crate::forge::worker_setup::RepoStatus::Done,
            detail: "write",
        }
    }

    fn with_worker() -> SetupProfile {
        SetupProfile {
            merge_login: Some("bot".into()),
            ..profile()
        }
    }

    #[tokio::test]
    async fn a_new_project_gives_the_merge_account_write_access_on_every_forge() {
        for forge in ALL {
            let fake = fake(State {
                exists: false,
                ..bare()
            });
            let planned = plan(&fake, forge, &target(), &with_worker()).await.unwrap();
            assert_eq!(
                kinds(&planned),
                vec![StepKind::CreateRepo, StepKind::WorkerAccess]
            );
            assert_eq!(planned.steps[1].detail.as_deref(), Some("bot"));
            let grant = granting(&fake);
            let results = apply_with(&fake, forge, &target(), &with_worker(), None, Some(&grant))
                .await
                .unwrap();
            assert!(results.iter().all(|r| r.done), "{results:?}");
            assert!(result_kinds(&results).contains(&StepKind::WorkerAccess));
            assert_eq!(
                fake.calls()
                    .iter()
                    .filter(|c| c.starts_with("grant"))
                    .collect::<Vec<_>>(),
                vec!["grant o/r bot"],
                "{forge:?}"
            );
            // Run again: the merge account can write now, nothing is granted twice.
            let again = apply_with(&fake, forge, &target(), &with_worker(), None, Some(&grant))
                .await
                .unwrap();
            assert!(again.is_empty(), "{again:?}");
        }
    }

    #[tokio::test]
    async fn every_account_gitoodo_merges_with_joins_the_merge_allowlist() {
        let limited = fake(State {
            protected: vec!["dev".into()],
            writers: vec!["bot".into()],
            allowlist: Some(vec!["bot".into()]),
            ..bare()
        });
        let profile = SetupProfile {
            own_login: Some("person".into()),
            ..with_worker()
        };
        let planned = plan(&limited, ForgeKind::Gitea, &target(), &profile)
            .await
            .unwrap();
        let access: Vec<_> = planned
            .steps
            .iter()
            .filter(|s| s.kind == StepKind::MergeAccess)
            .collect();
        assert_eq!(access.len(), 1);
        assert_eq!(access[0].detail.as_deref(), Some("person"));
        let results = apply_with(&limited, ForgeKind::Gitea, &target(), &profile, None, None)
            .await
            .unwrap();
        assert!(results.iter().all(|r| r.done), "{results:?}");
        assert_eq!(
            limited.state.lock().unwrap().allowlist,
            Some(vec!["bot".into(), "person".into()])
        );
        let again = plan(&limited, ForgeKind::Gitea, &target(), &profile)
            .await
            .unwrap();
        assert!(!kinds(&again).contains(&StepKind::MergeAccess));
        // A rule without an allowlist lets every writer merge: nothing to add.
        let open = fake(State {
            protected: vec!["dev".into()],
            ..bare()
        });
        let planned = plan(&open, ForgeKind::Gitea, &target(), &profile)
            .await
            .unwrap();
        assert!(!kinds(&planned).contains(&StepKind::MergeAccess));
    }

    #[tokio::test]
    async fn without_a_separate_merge_account_nothing_is_granted() {
        let fake = fake(State {
            exists: false,
            ..bare()
        });
        let grant = granting(&fake);
        let results = apply_with(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &profile(),
            None,
            Some(&grant),
        )
        .await
        .unwrap();
        assert!(!result_kinds(&results).contains(&StepKind::WorkerAccess));
        assert!(!fake.calls().iter().any(|c| c.starts_with("grant")));
    }

    #[tokio::test]
    async fn a_refused_grant_is_a_failed_step_with_its_reason() {
        use crate::forge::worker_setup::RepoStatus;
        for (status, detail, error, message) in [
            (
                RepoStatus::Failed,
                "the forge refused",
                "failed",
                Some("the forge refused"),
            ),
            (
                RepoStatus::Manual,
                "accept_invitation",
                "accept_invitation",
                None,
            ),
        ] {
            let fake = fake(State {
                exists: false,
                ..bare()
            });
            let grant = Grant {
                forge: &fake,
                status,
                detail,
            };
            let results = apply_with(
                &fake,
                ForgeKind::Gitea,
                &target(),
                &with_worker(),
                None,
                Some(&grant),
            )
            .await
            .unwrap();
            let access = results
                .iter()
                .find(|r| r.kind == StepKind::WorkerAccess)
                .unwrap();
            assert!(!access.done);
            assert_eq!(access.error.as_deref(), Some(error));
            assert_eq!(access.message.as_deref(), message);
            // The other steps still ran.
            assert!(results.iter().filter(|r| r.done).count() > 1, "{results:?}");
        }
        // No way to give access: a failed step, never a quiet skip.
        let fake = fake(State {
            exists: false,
            ..bare()
        });
        let results = apply_with(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &with_worker(),
            None,
            None,
        )
        .await
        .unwrap();
        let access = results
            .iter()
            .find(|r| r.kind == StepKind::WorkerAccess)
            .unwrap();
        assert_eq!(
            (access.done, access.error.as_deref()),
            (false, Some("unsupported"))
        );
    }

    #[tokio::test]
    async fn the_recommended_settings_fix_the_push_check_of_an_existing_repo() {
        use crate::readiness::{ReadinessProfile, gather_rules};
        let fake = fake(bare());
        let check = ReadinessProfile {
            merge_login: Some("bot".into()),
            ..readiness_profile(&profile())
        };
        let before = gather_rules(&fake, ForgeKind::Gitea, &repo(), &check).await;
        assert_eq!(before.can_push, Some(false));
        let planned = plan(&fake, ForgeKind::Gitea, &target(), &with_worker())
            .await
            .unwrap();
        assert!(kinds(&planned).contains(&StepKind::WorkerAccess));
        let grant = granting(&fake);
        let results = apply_with(
            &fake,
            ForgeKind::Gitea,
            &target(),
            &with_worker(),
            None,
            Some(&grant),
        )
        .await
        .unwrap();
        assert!(results.iter().all(|r| r.done), "{results:?}");
        let after = gather_rules(&fake, ForgeKind::Gitea, &repo(), &check).await;
        assert_eq!(after.can_push, Some(true));
    }

    /// The step's result for `kind`.
    fn result_of(results: &[StepResult], kind: StepKind) -> &StepResult {
        results.iter().find(|r| r.kind == kind).unwrap()
    }

    /// A base branch nobody may push to (ki-einfach-verstehen, 2026-12-04): the forge refused
    /// the file and the setup blamed the token. The workflow now comes as a pull request, and
    /// the gate check waits for it instead of holding every pull request.
    #[tokio::test]
    async fn a_locked_base_gets_the_workflow_as_a_pull_request() {
        let locked = || State {
            protected: vec!["dev".into()],
            locked: vec!["dev".into()],
            ..bare()
        };
        let fake = fake(locked());
        let p = plan(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        let ci = p
            .steps
            .iter()
            .find(|s| s.kind == StepKind::CiWorkflow)
            .unwrap();
        assert!(ci.via_pull);
        assert!(
            p.skipped
                .contains(&Skipped::new(StepKind::RequireGateCheck, "workflow-pull"))
        );
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        let ci = result_of(&results, StepKind::CiWorkflow);
        assert!(ci.done, "{ci:?}");
        assert_eq!(ci.missing_permission, None);
        assert_eq!(
            ci.pull,
            Some(ProposedPull {
                number: 40,
                url: "http://x/o/r/pulls/40".into()
            })
        );
        let calls = fake.calls();
        assert!(!calls.iter().any(|c| c.starts_with("file ")), "{calls:?}");
        assert!(
            !calls.iter().any(|c| c.starts_with("require-check")),
            "{calls:?}"
        );
        let commit = calls.iter().find(|c| c.starts_with("commit ")).unwrap();
        assert!(
            commit.starts_with(&format!("commit {GATE_BRANCH_PREFIX}-")),
            "{commit}"
        );
        assert!(commit.ends_with(" .forgejo/workflows/gate.yml"), "{commit}");
        assert!(
            calls
                .iter()
                .any(|c| c.starts_with("pull ") && c.ends_with(" dev"))
        );
        let written = fake.state.lock().unwrap().written.clone();
        assert!(written[0].contains("branches: [dev]"), "{}", written[0]);

        // A second run finds the open pull request and opens no other.
        let again = plan(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        assert!(!kinds(&again).contains(&StepKind::CiWorkflow));
        assert!(again.skipped.contains(&Skipped {
            url: Some("http://x/o/r/pulls/40".into()),
            ..Skipped::new(StepKind::CiWorkflow, "pull-open")
        }));
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        let ci = result_of(&results, StepKind::CiWorkflow);
        assert_eq!(ci.skipped, Some("pull-open"));
        assert_eq!(ci.settings_url.as_deref(), Some("http://x/o/r/pulls/40"));
        assert_eq!(fake.state.lock().unwrap().pulls.len(), 1);
    }

    /// A rule the plan could not see refuses the commit: the workflow still arrives, as a pull
    /// request, and the check is not required in the same run.
    #[tokio::test]
    async fn a_refused_commit_falls_back_to_a_pull_request() {
        let mut fake = fake(bare());
        fake.deny = Some("file");
        let results = apply(&fake, ForgeKind::GitHub, &target(), &profile())
            .await
            .unwrap();
        let ci = result_of(&results, StepKind::CiWorkflow);
        assert!(ci.done && ci.pull.is_some(), "{ci:?}");
        assert_eq!(
            result_of(&results, StepKind::RequireGateCheck).skipped,
            Some("workflow-pull")
        );
        assert!(!fake.calls().iter().any(|c| c.starts_with("require-check")));
    }

    /// The pull request cannot be opened either: that is a missing permission, and the step
    /// points at the forge page where the person can do it by hand.
    #[tokio::test]
    async fn a_refused_pull_request_names_the_permission_and_the_forge_page() {
        let mut fake = fake(State {
            protected: vec!["dev".into()],
            locked: vec!["dev".into()],
            ..bare()
        });
        fake.deny = Some("commit");
        let results = apply(&fake, ForgeKind::Gitea, &target(), &profile())
            .await
            .unwrap();
        let ci = result_of(&results, StepKind::CiWorkflow);
        assert!(!ci.done);
        assert_eq!(ci.missing_permission.as_deref(), Some("write:repository"));
        assert_eq!(ci.settings_url.as_deref(), Some("http://x/o/r/settings"));
        assert_eq!(
            result_of(&results, StepKind::RequireGateCheck).skipped,
            Some("workflow-pull")
        );
    }

    /// Every failed step that has a settings page links it; a done step links nothing.
    #[tokio::test]
    async fn a_failed_setting_links_the_forge_page() {
        let mut fake = fake(bare());
        fake.deny = Some("label");
        let results = apply(&fake, ForgeKind::GitLab, &target(), &profile())
            .await
            .unwrap();
        let labels = result_of(&results, StepKind::Labels);
        assert!(!labels.done);
        assert_eq!(
            labels.settings_url.as_deref(),
            Some("http://x/o/r/-/labels")
        );
        assert!(
            results
                .iter()
                .filter(|r| r.done)
                .all(|r| r.settings_url.is_none())
        );
    }

    #[test]
    fn manual_pages_per_forge() {
        let r = repo();
        let at = |forge, step| manual_url(forge, &r, step).unwrap_or_default();
        assert_eq!(
            at(ForgeKind::Gitea, StepKind::MergeStyle),
            "http://x/o/r/settings"
        );
        assert_eq!(
            at(ForgeKind::GitLab, StepKind::DeleteBranchAfterMerge),
            "http://x/o/r/-/settings/merge_requests"
        );
        assert_eq!(
            at(ForgeKind::Gitea, StepKind::ProtectBase),
            "http://x/o/r/settings/branches"
        );
        assert_eq!(
            at(ForgeKind::GitHub, StepKind::LockBase),
            "http://x/o/r/settings/branches"
        );
        assert_eq!(
            at(ForgeKind::GitHub, StepKind::CiWorkflow),
            "http://x/o/r/settings/actions"
        );
        assert_eq!(
            at(ForgeKind::Gitea, StepKind::WorkerAccess),
            "http://x/o/r/settings/collaboration"
        );
        assert_eq!(
            at(ForgeKind::GitLab, StepKind::WorkerAccess),
            "http://x/o/r/-/project_members"
        );
        for step in [
            StepKind::CreateRepo,
            StepKind::LocalCopy,
            StepKind::Activate,
        ] {
            assert_eq!(manual_url(ForgeKind::Gitea, &r, step), None);
        }
    }

    #[test]
    fn every_template_carries_the_checks_at_its_indent() {
        for kind in [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab] {
            let (_, template) = workflow(kind);
            let out = render(template, "gate", "dev", "ubuntu-latest");
            for placeholder in ["{{check}}", "{{branch}}", "{{runner}}", "{{checks}}"] {
                assert!(!out.contains(placeholder), "{kind:?}: {out}");
            }
            assert!(!out.contains("Replace this"), "{kind:?}");
            let first = CHECKS.lines().next().unwrap();
            let line = out.lines().find(|l| l.ends_with(first)).unwrap();
            let indent = &line[..line.len() - first.len()];
            // Every script line sits at the same indent, so the block scalar holds all of it.
            let block: Vec<&str> = out
                .lines()
                .skip_while(|l| !l.ends_with(first))
                .take(CHECKS.lines().count())
                .map(|l| l.strip_prefix(indent).unwrap_or(l))
                .collect();
            assert_eq!(block, CHECKS.lines().collect::<Vec<_>>(), "{kind:?}");
            assert!(out.contains("GATE_FIX"), "{kind:?}");
            assert!(out.contains("GATE_FILE"), "{kind:?}");
        }
    }

    /// Runs the gate script in a folder with `files` and only `tools` on the `PATH`.
    #[cfg(unix)]
    fn gate(files: &[(&str, &str)], tools: &[(&str, &str)]) -> (i32, String) {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (src, bin) = (dir.path().join("src"), dir.path().join("bin"));
        std::fs::create_dir_all(src.join(".gitoodo")).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        for (name, body) in files {
            std::fs::write(src.join(name), body).unwrap();
        }
        let log = dir.path().join("log");
        // What every runner image has.
        for base in ["sh", "grep"] {
            let found = ["/bin", "/usr/bin"]
                .iter()
                .map(|d| std::path::Path::new(d).join(base))
                .find(|p| p.is_file())
                .unwrap();
            std::os::unix::fs::symlink(found, bin.join(base)).unwrap();
        }
        for (name, body) in tools {
            let path = bin.join(name);
            if body.starts_with('/') {
                std::os::unix::fs::symlink(body, &path).unwrap();
            } else {
                let script = format!(
                    "#!/bin/sh\necho \"{name} $*\" >> '{}'\n{body}\n",
                    log.display()
                );
                std::fs::write(&path, script).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(CHECKS)
            .current_dir(&src)
            .env_clear()
            .env("PATH", &bin)
            .env("GATE_FILE", ".forgejo/workflows/gate.yml")
            .env("GATE_FIX", "Use a runner that has it.")
            .output()
            .unwrap();
        let text = format!(
            "{}{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        (out.status.code().unwrap_or(-1), text)
    }

    #[cfg(unix)]
    #[test]
    fn the_gate_names_a_tool_the_runner_lacks_and_fails() {
        let (code, out) = gate(&[("package.json", "{}"), ("package-lock.json", "{}")], &[]);
        assert_eq!(code, 1, "{out}");
        assert!(
            out.contains("the runner has no 'node', which this Node.js project needs"),
            "{out}"
        );
        assert!(out.contains("Use a runner that has it."), "{out}");
        assert!(out.contains(".forgejo/workflows/gate.yml"), "{out}");
        assert!(out.contains(".gitoodo/gate.sh"), "{out}");

        let (code, out) = gate(&[("Cargo.toml", ""), ("Cargo.lock", "")], &[("cargo", "")]);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("cargo test --workspace --locked"), "{out}");
        assert!(out.contains("checked Rust"), "{out}");
        let (code, out) = gate(&[("Cargo.toml", "")], &[("cargo", "exit 101")]);
        assert_eq!(code, 101, "a failing test fails the check: {out}");
        let (code, out) = gate(&[("go.mod", "")], &[]);
        assert_eq!(code, 1, "{out}");
        assert!(
            out.contains("no 'go', which this Go project needs"),
            "{out}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_gate_runs_the_projects_own_file_or_says_nothing_was_checked() {
        let (code, out) = gate(&[], &[]);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("nothing was checked"), "{out}");
        // The project's own file runs alone, its exit code is the check's.
        let own = [
            (".gitoodo/gate.sh", "echo own checks; exit 3"),
            ("Cargo.toml", ""),
        ];
        let (code, out) = gate(&own, &[("cargo", "")]);
        assert_eq!(code, 3, "{out}");
        assert!(out.contains("own checks"), "{out}");
        assert!(!out.contains("cargo test"), "{out}");
        let (code, out) = gate(
            &[("Makefile", "lint:\n\ttrue\ntest:\n\ttrue\n")],
            &[("make", "")],
        );
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("make test"), "{out}");
    }

    #[cfg(unix)]
    #[test]
    fn the_gate_runs_a_node_projects_declared_scripts_with_its_package_manager() {
        let Some(node) = std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|p| p.join("node"))
                .find(|p| p.is_file())
        }) else {
            return;
        };
        let node = node.to_string_lossy().into_owned();
        let pkg = r#"{"scripts":{"lint":"x","test":"echo \"Error: no test specified\" && exit 1","build":"x"}}"#;
        let files = [("package.json", pkg), ("pnpm-lock.yaml", "")];
        let (code, out) = gate(&files, &[("node", &node), ("pnpm", "")]);
        assert_eq!(code, 0, "{out}");
        let calls: Vec<&str> = out.lines().filter(|l| l.starts_with("pnpm ")).collect();
        assert_eq!(
            calls,
            [
                "pnpm install --frozen-lockfile",
                "pnpm run lint",
                "pnpm run build"
            ],
            "{out}"
        );
        // Without pnpm on the runner it says so, also without corepack.
        let (code, out) = gate(&files, &[("node", &node)]);
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("no 'pnpm'"), "{out}");
    }
}
