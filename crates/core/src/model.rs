//! Domain types shared by the forge adapters, the store and the sync engine.
//! They are forge-neutral: every adapter maps its API payloads onto these types.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// Stable account id chosen by the app when the account is added (not the forge's user id).
pub type AccountId = String;

/// Which API family an account talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    /// Forgejo and Gitea share `/api/v1`.
    Gitea,
    GitHub,
    GitLab,
}

impl ForgeKind {
    /// Name of the API family in log lines. `Gitea` covers Forgejo too, and which of the two a
    /// host runs is not known without a signed-in request, so logs say `gitea-compatible`
    /// instead of claiming Gitea for a Forgejo server.
    #[must_use]
    pub const fn log_name(self) -> &'static str {
        match self {
            Self::Gitea => "gitea-compatible",
            Self::GitHub => "github",
            Self::GitLab => "gitlab",
        }
    }
}

/// The authenticated user of an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub login: String,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
}

/// A repository (GitLab: project) the token can see.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Repo {
    /// `owner/name`; GitLab: `path_with_namespace` (may contain several `/`).
    pub full_name: String,
    /// Owner, organisation or GitLab group path (everything before the last `/`).
    pub owner: String,
    /// Forge-side numeric id, needed by GitLab (`/projects/:id`).
    pub forge_id: u64,
    pub html_url: String,
    /// Size of the repository in KiB as the forge reports it (Gitea/Forgejo and GitHub `size`,
    /// GitLab `statistics.repository_size`), for the space estimate of the clones (#755); `None`
    /// when the forge does not say.
    #[serde(default)]
    pub size_kb: Option<u64>,
}

/// Issue or pull/merge request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueKind {
    Issue,
    Pull,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub repo: String,
    pub number: u64,
    pub kind: IssueKind,
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub author: String,
    /// Login of whoever wrote the last comment (or the author when there is none).
    pub last_commenter: Option<String>,
    pub comments: u32,
    pub open: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    /// `html_url` exactly as the API returned it; see `forge::url::rewrite_origin`.
    pub html_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: u64,
    pub author: String,
    pub body: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub html_url: String,
}

/// One page of a repo's closed issues and pulls (`ForgeAdapter::closed_page`), newest first as
/// the forge orders them; the app sorts again on its side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuePage {
    pub items: Vec<ClosedIssue>,
    /// The forge has a further page.
    pub more: bool,
    /// How many closed issues and pulls the repo has in all, where the forge says so.
    pub total: Option<u64>,
}

/// A closed issue or pull of an [`IssuePage`]: when it was closed and whether a pull was merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedIssue {
    #[serde(flatten)]
    pub issue: Issue,
    /// When it was closed or merged; `None` where the forge does not say.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub closed_at: Option<OffsetDateTime>,
    /// A pull that was merged rather than closed unmerged; always `false` for issues.
    pub merged: bool,
    /// Why an issue was closed, where the forge records it (GitHub's `state_reason`); `None` for
    /// pulls and on forges without the field (Forgejo, Gitea, GitLab).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<CloseReason>,
}

/// Why an issue was closed (GitHub `state_reason`): done, or closed without doing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseReason {
    Completed,
    /// Not planned, or closed as a duplicate.
    NotPlanned,
}

impl CloseReason {
    /// GitHub's `state_reason`; `reopened` and unknown values say nothing about the close.
    #[must_use]
    pub fn from_state_reason(value: Option<&str>) -> Option<Self> {
        match value? {
            "completed" => Some(Self::Completed),
            "not_planned" | "duplicate" => Some(Self::NotPlanned),
            _ => None,
        }
    }
}

/// Filter for issue queries; adapters translate it into their query parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueQuery {
    /// Labels that must all be present.
    pub labels: Vec<String>,
    /// Only items assigned to this login.
    pub assignee: Option<String>,
    /// `None` means issues and pulls.
    pub kind: Option<IssueKind>,
}

/// Open-issue count of one label in one repo (dashboard row cell).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelCount {
    pub label: String,
    pub open: u32,
    /// Web list of the open issues with this label, origin as the forge reported it (see
    /// `forge::url::rewrite_origin`); the repo's issue list when the forge cannot filter by name.
    pub url: String,
}

/// Where a pull/merge request stands on the forge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PullState {
    Open,
    Merged,
    /// Closed without a merge.
    Closed,
}

/// Combined result of a pull request's status checks (commit statuses, check runs, pipelines).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChecksState {
    /// No check reported anything for the head commit.
    None,
    /// At least one check is queued or running and none failed.
    Pending,
    Success,
    /// At least one check failed, errored, was cancelled or timed out.
    Failure,
}

/// Whether the forge would merge the pull request now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mergeable {
    Yes,
    /// Merge conflicts with the target branch.
    Conflict,
    /// No conflict, but a rule blocks it (required checks or reviews, draft, branch behind).
    Blocked,
    /// The forge has not computed it (yet).
    Unknown,
}

/// An open pull/merge request with what the dashboard shows about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullStatus {
    pub number: u64,
    pub title: String,
    /// `html_url` exactly as the API returned it; see `forge::url::rewrite_origin`.
    pub html_url: String,
    /// Issues of the same repo the description closes (`Closes #12`), ascending.
    pub linked_issues: Vec<u64>,
    pub checks: ChecksState,
    /// The checks that failed on the head commit, in the forge's order, so the user sees what
    /// broke and can open the run; empty unless `checks` is `Failure`.
    #[serde(default)]
    pub failed_checks: Vec<FailedCheck>,
    pub mergeable: Mergeable,
    /// Last update of the pull request (pushes and comments bump it); `None` when the forge did
    /// not report it.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
    /// Login of the account that opened it; empty when the forge did not say (older data).
    #[serde(default)]
    pub author: String,
    /// Opened by a separate orchestrator account of this forge host (#709, #764): the
    /// orchestrator repairs it itself, so it does not wait for the user. Set by the sync, never by
    /// an adapter; always false while the orchestrator writes with the user's own account.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_orchestrator: bool,
    /// The account that opened it no longer exists: the forge shows its placeholder for a deleted
    /// account (Forgejo/Gitea `Ghost` with id -1, GitHub `ghost`, GitLab's "Ghost User"). Then
    /// whoever hands it over with write access answers for it ([`crate::care_order`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub author_gone: bool,
    /// A person's open pull request outside Gitoodo's care: no care label and no worker's pull
    /// request ([`crate::care_order::outside`]). Set by the sync, never by an adapter.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside_care: bool,
    /// What Gitoodo did with it as an orphaned pull request ([`crate::care_order::orphan`]):
    /// adopted, asked, or left by a person's decision. Set by the sync, never by an adapter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orphan: Option<crate::care_order::orphan::Mark>,
    /// Start of the description ([`body_excerpt`]) for the app's search; empty in older data.
    #[serde(default)]
    pub body: String,
    /// Label names as the forge returned them, for the app's search; empty in older data.
    #[serde(default)]
    pub labels: Vec<String>,
    /// Name of the branch the pull request merges from (`gitoodo/12-title`); empty when the
    /// forge did not say (older data). Only a branch the dispatcher made itself is its to update
    /// and merge, never a person's branch that happens to close the same issue.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub head_branch: String,
    /// A draft (Forgejo/Gitea also by a `WIP:`/`[WIP]` title, [`crate::forge::pulls::wip_title`]):
    /// not ready, so nobody hands it over to Gitoodo's care (#2376).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// The branch is not proven to live in this repository: a fork, or a forge that did not name
    /// the head's repository ([`crate::forge::pulls::is_fork`]). Gitoodo never pushes to it (#2376).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fork: bool,
}

/// How many characters of an issue or pull description the dashboard rows carry for search.
/// Enough for the text people search for, small enough that a repo with hundreds of open items
/// keeps its snapshot event light.
pub const BODY_EXCERPT_CHARS: usize = 4000;

/// The first [`BODY_EXCERPT_CHARS`] characters of `body`, cut on a character boundary.
#[must_use]
pub fn body_excerpt(body: &str) -> String {
    match body.char_indices().nth(BODY_EXCERPT_CHARS) {
        Some((end, _)) => body[..end].to_owned(),
        None => body.to_owned(),
    }
}

/// One failed check of a pull request's head commit: a commit-status context (`ci/test`), a
/// GitHub check run or a GitLab pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedCheck {
    pub name: String,
    /// The forge's short text for it (`Failing after 2m`); `None` when it gave none.
    #[serde(default)]
    pub description: Option<String>,
    /// The CI run page (absolute http(s)); `None` when the forge reported none.
    #[serde(default)]
    pub url: Option<String>,
}

/// A new issue; `labels` and `assignees` are names/logins (the adapters resolve forge ids).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewIssue {
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
}

/// Fields to change on an issue or pull; `None` leaves a field as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueEdit {
    pub title: Option<String>,
    pub body: Option<String>,
}

/// A new pull/merge request from branch `head` into branch `base`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPull {
    pub title: String,
    pub body: String,
    pub head: String,
    pub base: String,
}

/// How a pull request is merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MergeMethod {
    Merge,
    Squash,
    /// Not offered by GitLab's merge call.
    Rebase,
    /// Fast-forward only (Gitea/Forgejo `fast-forward-only`); GitHub and GitLab have no such call.
    #[serde(rename = "fast-forward")]
    FastForward,
}

impl std::fmt::Display for MergeMethod {
    /// The name used in settings and the run log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Merge => "merge",
            Self::Squash => "squash",
            Self::Rebase => "rebase",
            Self::FastForward => "fast-forward",
        })
    }
}

/// What the forge lets Gitoodo do for merging in one repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeOptions {
    /// Methods the repo settings allow and Gitoodo's merge call can execute.
    pub methods: Vec<MergeMethod>,
    /// The forge can merge by itself once the branch protection is satisfied.
    pub auto_merge: bool,
    /// The forge only merges a branch that contains the base head, whatever the method
    /// (GitLab fast-forward and semi-linear projects), and can rebase it itself.
    #[serde(default)]
    pub linear: bool,
}

/// One status check of a pull request's head commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub name: String,
    pub state: ChecksState,
}

/// The status checks that gate a merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredChecks {
    /// `false` when the forge would not reveal which checks are required (no permission to read
    /// the branch protection); `checks` then lists every check of the head commit.
    pub required_known: bool,
    /// A required check nobody reported yet counts as pending.
    pub checks: Vec<CheckResult>,
    /// Every check the head commit reported, required or not, for repo-level gates (#569).
    #[serde(default)]
    pub reported: Vec<CheckResult>,
}

impl RequiredChecks {
    /// Adds the checks a repo requires on top of the forge's (#569): each listed name counts
    /// with the worst state it reported, and as pending while nobody reported it.
    #[must_use]
    pub fn with_extra(mut self, names: &[String]) -> Self {
        for name in names {
            if self.checks.iter().any(|c| &c.name == name) {
                continue;
            }
            let state = self
                .reported
                .iter()
                .filter(|c| &c.name == name)
                .map(|c| c.state)
                .reduce(crate::forge::pulls::worst)
                .unwrap_or(ChecksState::Pending);
            self.checks.push(CheckResult {
                name: name.clone(),
                state,
            });
        }
        self
    }

    /// The required checks nothing on the head commit reported (#2064): by exact name or, as
    /// Forgejo and Gitea allow, as a glob over the reported contexts. Without known rules nothing
    /// is required, so nothing is missing.
    #[must_use]
    pub fn missing(&self) -> Vec<String> {
        if !self.required_known {
            return Vec::new();
        }
        self.checks
            .iter()
            .filter(|c| {
                !self.reported.iter().any(|r| {
                    r.name == c.name || crate::forge::glob::matches(&c.name, &r.name, None)
                })
            })
            .map(|c| c.name.clone())
            .collect()
    }

    /// Whether any check the head commit reported is still queued or running.
    #[must_use]
    pub fn any_reported_pending(&self) -> bool {
        self.reported
            .iter()
            .any(|c| c.state == ChecksState::Pending)
    }

    /// Worst state over all checks; `None` without any check.
    #[must_use]
    pub fn state(&self) -> ChecksState {
        self.checks.iter().fold(ChecksState::None, |acc, c| {
            crate::forge::pulls::worst(acc, c.state)
        })
    }
}

#[cfg(test)]
mod required_checks_tests {
    use super::*;

    fn check(name: &str, state: ChecksState) -> CheckResult {
        CheckResult {
            name: name.to_owned(),
            state,
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn extra_checks_add_to_the_forge_set() {
        let base = RequiredChecks {
            required_known: true,
            checks: vec![check("build", ChecksState::Success)],
            reported: vec![
                check("build", ChecksState::Success),
                check("lint", ChecksState::Failure),
                check("e2e", ChecksState::Success),
            ],
        };
        // Default: nothing configured, the forge's set is untouched.
        assert_eq!(base.clone().with_extra(&[]), base);
        // A reported green check passes, a failing one blocks, an unreported one waits.
        assert_eq!(
            base.clone().with_extra(&names(&["e2e"])).state(),
            ChecksState::Success
        );
        assert_eq!(
            base.clone().with_extra(&names(&["e2e", "lint"])).state(),
            ChecksState::Failure
        );
        assert_eq!(
            base.clone().with_extra(&names(&["missing"])).state(),
            ChecksState::Pending
        );
        // Already-required names are not added twice.
        assert_eq!(base.clone().with_extra(&names(&["build"])).checks.len(), 1);
    }

    /// #2064: a required check nothing reported is missing; one a reported context matches (by
    /// name or glob) is not, and rules the forge hides require nothing.
    #[test]
    fn missing_required_checks_are_named() {
        let rules = RequiredChecks {
            required_known: true,
            checks: vec![
                check("gate/nas", ChecksState::Pending),
                check("ci/*", ChecksState::Success),
            ],
            reported: vec![check("ci/build", ChecksState::Success)],
        };
        assert_eq!(rules.missing(), names(&["gate/nas"]));
        assert!(!rules.any_reported_pending());
        let hidden = RequiredChecks {
            required_known: false,
            ..rules.clone()
        };
        assert!(hidden.missing().is_empty());
        let running = RequiredChecks {
            reported: vec![check("lint", ChecksState::Pending)],
            ..rules
        };
        assert!(running.any_reported_pending());
    }
}

#[cfg(test)]
mod excerpt_tests {
    use super::{BODY_EXCERPT_CHARS, body_excerpt};

    #[test]
    fn short_bodies_stay_whole() {
        assert_eq!(body_excerpt("Fix the login"), "Fix the login");
        assert_eq!(body_excerpt(""), "");
    }

    #[test]
    fn long_bodies_are_cut_on_a_character_boundary() {
        let long = "ä".repeat(BODY_EXCERPT_CHARS + 10);
        let cut = body_excerpt(&long);
        assert_eq!(cut.chars().count(), BODY_EXCERPT_CHARS);
        assert!(long.starts_with(&cut));
    }
}

#[cfg(test)]
mod forge_kind_tests {
    use super::ForgeKind;

    /// A Forgejo host is not logged as "Gitea".
    #[test]
    fn logs_name_the_api_family_neutrally() {
        assert_eq!(ForgeKind::Gitea.log_name(), "gitea-compatible");
        assert_eq!(ForgeKind::GitHub.log_name(), "github");
        assert_eq!(ForgeKind::GitLab.log_name(), "gitlab");
    }
}
