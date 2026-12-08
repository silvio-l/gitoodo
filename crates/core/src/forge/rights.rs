//! The rights Gitoodo needs per forge and mode (#567), and a check of what a token really holds.
//!
//! `required` is data: per forge and mode the token scopes and the repository role behind every
//! right, each with a short English explanation key the frontend translates. `check` asks the
//! forge for the token's user, its role on the repository and the scopes it lacks, and returns
//! the rights that are missing. Neither function ever sees or returns the token.

use serde::{Deserialize, Serialize};

use super::{ForgeAdapter, ForgeError};
use crate::model::ForgeKind;
use crate::orchestration::trust::Permission;

/// What the app does with the repository: `Direct` only changes it on the user's behalf, the
/// `Orchestrator` also merges, tunes repo settings and manages labels and statuses on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Direct,
    Orchestrator,
}

/// One capability the token must give.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Right {
    Push,
    Merge,
    RepoSettings,
    Labels,
    Issues,
    Statuses,
    /// Creating or deleting repositories from Gitoodo (#978): optional, only the setup of a new
    /// repository and the delete in the removal dialog need it.
    ManageRepos,
    /// Creating tags and forge releases (#1140): only release steps need it, so it is checked by
    /// [`check_release`] and never by [`check`].
    Releases,
}

/// A right with what grants it on one forge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RightNeed {
    pub right: Right,
    /// Short English explanation key, e.g. `rights.merge`.
    pub key: &'static str,
    /// Token scopes or permissions of the forge that grant it (any one suffices).
    pub scopes: Vec<&'static str>,
    /// GitHub fine-grained repository permissions that grant it, in the token page's words (all
    /// are needed); empty on the other forges, whose tokens only know `scopes`.
    pub permissions: Vec<&'static str>,
    /// The lowest repository role that holds it.
    pub role: &'static str,
    /// Only one occasional action needs it (creating or deleting repositories): listed, so the
    /// token covers everything, but never counted as missing for a repository's work.
    pub optional: bool,
}

const fn key(right: Right) -> &'static str {
    match right {
        Right::Push => "rights.push",
        Right::Merge => "rights.merge",
        Right::RepoSettings => "rights.repo_settings",
        Right::Labels => "rights.labels",
        Right::Issues => "rights.issues",
        Right::Statuses => "rights.statuses",
        Right::ManageRepos => "rights.manage_repos",
        Right::Releases => "rights.releases",
    }
}

const fn role(right: Right) -> &'static str {
    match right {
        Right::RepoSettings | Right::ManageRepos => "admin",
        _ => "write",
    }
}

fn scopes(kind: ForgeKind, right: Right) -> Vec<&'static str> {
    match (kind, right) {
        (ForgeKind::GitHub, Right::Statuses) => vec!["repo", "repo:status"],
        // Classic tokens delete only with `delete_repo`; creating needs `repo` alone.
        (ForgeKind::GitHub, Right::ManageRepos) => vec!["delete_repo"],
        // Repositories of organisations: creating and deleting them (#978).
        (ForgeKind::Gitea, Right::ManageRepos) => vec!["write:organization"],
        (ForgeKind::GitHub, _) => vec!["repo"],
        (ForgeKind::Gitea, Right::Labels | Right::Issues) => vec!["write:issue"],
        (ForgeKind::Gitea, _) => vec!["write:repository"],
        (ForgeKind::GitLab, _) => vec!["api"],
    }
}

/// The fine-grained permissions of a GitHub token behind `right`; labels on pull requests and
/// merges need the pull request permission besides contents and issues.
fn permissions(kind: ForgeKind, right: Right) -> Vec<&'static str> {
    if kind != ForgeKind::GitHub {
        return Vec::new();
    }
    match right {
        Right::Push => vec!["Contents: Read and write"],
        Right::Merge => vec!["Contents: Read and write", "Pull requests: Read and write"],
        Right::RepoSettings => vec!["Administration: Read and write"],
        Right::Labels => vec!["Issues: Read and write", "Pull requests: Read and write"],
        Right::Issues => vec!["Issues: Read and write"],
        Right::Statuses => vec!["Commit statuses: Read and write"],
        Right::ManageRepos => vec!["Administration: Read and write"],
        Right::Releases => vec!["Contents: Read and write"],
    }
}

fn rights(mode: Mode) -> &'static [Right] {
    match mode {
        Mode::Direct => &[Right::Push, Right::Issues],
        Mode::Orchestrator => &[
            Right::Push,
            Right::Merge,
            Right::RepoSettings,
            Right::Labels,
            Right::Issues,
            Right::Statuses,
        ],
    }
}

/// The orchestrator's occasional rights on `kind`: GitLab's `api` already covers them.
fn optional_rights(kind: ForgeKind, mode: Mode) -> &'static [Right] {
    match (kind, mode) {
        (ForgeKind::Gitea | ForgeKind::GitHub, Mode::Orchestrator) => &[Right::ManageRepos],
        _ => &[],
    }
}

fn need(kind: ForgeKind, right: Right, optional: bool) -> RightNeed {
    RightNeed {
        right,
        key: key(right),
        scopes: scopes(kind, right),
        permissions: permissions(kind, right),
        role: role(right),
        optional,
    }
}

/// The rights `mode` needs on forge `kind`, with the scopes and role behind each; the one source
/// of the token's permissions per forge and mode beyond the base scopes the adapters check
/// (#567, #978). Optional rights come last.
#[must_use]
pub fn required(kind: ForgeKind, mode: Mode) -> Vec<RightNeed> {
    rights(mode)
        .iter()
        .map(|&right| need(kind, right, false))
        .chain(
            optional_rights(kind, mode)
                .iter()
                .map(|&right| need(kind, right, true)),
        )
        .collect()
}

/// What release management needs on forge `kind` (#1140): changing milestones (the issues right)
/// and creating tags and releases.
#[must_use]
pub fn release_rights(kind: ForgeKind) -> Vec<RightNeed> {
    [Right::Issues, Right::Releases]
        .iter()
        .map(|&right| need(kind, right, false))
        .collect()
}

/// The permission behind `right` on forge `kind` in words, for an error that says what to grant:
/// token scopes, GitHub's fine-grained permissions, the role and the forge's own tag protection.
#[must_use]
pub fn need_text(kind: ForgeKind, right: Right) -> String {
    let need = need(kind, right, false);
    let mut text = match kind {
        ForgeKind::GitHub => format!(
            "the fine-grained permission {} (classic token: the {} scope) and write access",
            need.permissions.join(" and "),
            need.scopes.join(" or "),
        ),
        ForgeKind::Gitea => format!(
            "the token scope {} and write access to the repository",
            need.scopes.join(" or ")
        ),
        // The role the check counts (`role_holds`): Developer is GitLab's write access.
        ForgeKind::GitLab => format!(
            "the token scope {} and at least the Developer role in the project",
            need.scopes.join(" or ")
        ),
    };
    if right == Right::Releases {
        text.push_str(match kind {
            ForgeKind::GitHub => "; a ruleset on tags may also forbid it",
            ForgeKind::Gitea => "; a protected tag also needs to be allowed by its tag protection",
            ForgeKind::GitLab => {
                "; a protected tag needs the role its protection allows, usually Maintainer"
            }
        });
    }
    text
}

/// Which release-management rights the token of `adapter` lacks on `repo` (full name), checked
/// before a release is completed (#1140). Same rules as [`check`]: an unknown role lacks them,
/// scopes the forge cannot probe are not guessed. Tag protection rules are not read; a protected
/// tag shows up as a refusal when the tag is created.
///
/// # Errors
/// The forge error when the token is invalid, the repository is not visible or the forge fails.
pub async fn check_release(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &str,
) -> Result<Vec<MissingRight>, ForgeError> {
    let user = adapter.current_user().await?;
    let found = adapter
        .list_repos()
        .await?
        .into_iter()
        .find(|r| r.full_name.eq_ignore_ascii_case(repo))
        .ok_or(ForgeError::NotFound)?;
    let permission = adapter
        .user_permission(&found, &user.login)
        .await
        .unwrap_or(Permission::Unknown);
    let lacking = lacking_scopes(adapter).await;
    Ok(missing_of(release_rights(kind), permission, &lacking))
}

/// Which of the release rights `needed` the token of `adapter` surely lacks on `repo`, checked
/// in the plan before a release is completed (#1139), so a missing right shows before the first
/// write and not as the failure of a step. Best effort and without guessing, unlike
/// [`check_release`]: a user, role or scope list the forge does not reveal counts as given, and
/// the step's own refusal still names the right then.
pub async fn missing_release_rights(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &crate::model::Repo,
    needed: &[Right],
) -> Vec<MissingRight> {
    if needed.is_empty() {
        return Vec::new();
    }
    let Ok(user) = adapter.current_user().await else {
        return Vec::new();
    };
    let permission = adapter
        .user_permission(repo, &user.login)
        .await
        .unwrap_or(Permission::Unknown);
    let lacking = lacking_scopes(adapter).await;
    let needs: Vec<RightNeed> = release_rights(kind)
        .into_iter()
        .filter(|n| needed.contains(&n.right))
        .collect();
    let known = if permission == Permission::Unknown {
        Permission::Admin
    } else {
        permission
    };
    missing_of(needs, known, &lacking)
}

/// Every scope the token of `adapter` lacks: the base ones and the optional extra ones (#978).
async fn lacking_scopes(adapter: &dyn ForgeAdapter) -> Vec<String> {
    let mut lacking = adapter.missing_scopes().await.unwrap_or_default();
    lacking.extend(adapter.missing_extra_scopes().await.unwrap_or_default());
    lacking
}

/// A required right the token or its repository role does not give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissingRight {
    pub right: Right,
    pub key: &'static str,
    pub scopes: Vec<&'static str>,
    pub permissions: Vec<&'static str>,
    pub role: &'static str,
}

/// Result of [`check`]; never contains the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RightsCheck {
    pub mode: Mode,
    pub missing: Vec<MissingRight>,
}

impl RightsCheck {
    #[must_use]
    pub fn complete(&self) -> bool {
        self.missing.is_empty()
    }
}

const fn rank(permission: Permission) -> u8 {
    match permission {
        Permission::Admin => 3,
        Permission::Maintain => 2,
        Permission::Write => 1,
        Permission::Read | Permission::Unknown => 0,
    }
}

fn role_holds(permission: Permission, needed: &str) -> bool {
    let min = if needed == "admin" { 3 } else { 1 };
    rank(permission) >= min
}

/// Which of the rights `mode` needs the token of `adapter` lacks on `repo` (full name). A role the
/// forge does not reveal counts as missing for every role-bound right; scopes the forge cannot
/// probe are not guessed.
///
/// # Errors
/// The forge error when the token is invalid, the repository is not visible or the forge fails.
pub async fn check(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &str,
    mode: Mode,
) -> Result<RightsCheck, ForgeError> {
    let user = adapter.current_user().await?;
    let found = adapter
        .list_repos()
        .await?
        .into_iter()
        .find(|r| r.full_name == repo)
        .ok_or(ForgeError::NotFound)?;
    let permission = adapter
        .user_permission(&found, &user.login)
        .await
        .unwrap_or(Permission::Unknown);
    let lacking = lacking_scopes(adapter).await;
    let missing = missing_of(required(kind, mode), permission, &lacking);
    Ok(RightsCheck { mode, missing })
}

/// The rights the orchestrator's worker account needs (#764): every orchestrator right except the
/// repository settings, which the person sets up with their own account.
#[must_use]
pub fn worker_rights(kind: ForgeKind) -> Vec<RightNeed> {
    required(kind, Mode::Orchestrator)
        .into_iter()
        .filter(|n| n.right != Right::RepoSettings && !n.optional)
        .collect()
}

/// The worker account's access to one activated repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkerRepoAccess {
    /// Full name, `owner/name`.
    pub repo: String,
    /// The account sees the repository at all.
    pub visible: bool,
    /// Rights it lacks there (all of them when not visible).
    pub missing: Vec<MissingRight>,
}

/// Result of [`check_worker`]; never contains the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkerCheck {
    /// The login the token belongs to; the orchestrator acts as it.
    pub login: String,
    /// Token scopes the forge reports missing (forges without scope probing report none).
    pub missing_scopes: Vec<String>,
    /// One entry per checked repository, in the given order.
    pub repos: Vec<WorkerRepoAccess>,
}

impl WorkerCheck {
    /// The repositories the account cannot work on.
    #[must_use]
    pub fn lacking(&self) -> Vec<&WorkerRepoAccess> {
        self.repos
            .iter()
            .filter(|r| !r.missing.is_empty())
            .collect()
    }
}

fn missing_of(
    needs: Vec<RightNeed>,
    permission: Permission,
    lacking: &[String],
) -> Vec<MissingRight> {
    needs
        .into_iter()
        .filter(|need| !need.optional)
        .filter(|need| {
            !role_holds(permission, need.role)
                || need.scopes.iter().all(|s| lacking.iter().any(|l| l == s))
        })
        .map(|need| MissingRight {
            right: need.right,
            key: need.key,
            scopes: need.scopes,
            permissions: need.permissions,
            role: need.role,
        })
        .collect()
}

/// Checks a worker account (#764): its login, missing token scopes and its write access to each
/// of `repos` (full names). A repository it does not see lacks every right.
///
/// # Errors
/// The forge error when the token is invalid or the forge fails.
pub async fn check_worker(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repos: &[String],
) -> Result<WorkerCheck, ForgeError> {
    let user = adapter.current_user().await?;
    // Repository management is no worker's business: its scopes are not reported here.
    let lacking: Vec<String> = lacking_scopes(adapter)
        .await
        .into_iter()
        .filter(|s| super::scopes::classify(kind, s).1 != super::scopes::ScopeFeature::ManageRepos)
        .collect();
    let visible = adapter.list_repos().await?;
    let mut out = Vec::with_capacity(repos.len());
    for name in repos {
        let found = visible
            .iter()
            .find(|r| r.full_name.eq_ignore_ascii_case(name));
        let permission = match found {
            Some(repo) => adapter
                .user_permission(repo, &user.login)
                .await
                .unwrap_or(Permission::Unknown),
            None => Permission::Unknown,
        };
        out.push(WorkerRepoAccess {
            repo: name.clone(),
            visible: found.is_some(),
            missing: missing_of(worker_rights(kind), permission, &lacking),
        });
    }
    Ok(WorkerCheck {
        login: user.login,
        missing_scopes: lacking,
        repos: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worker_account_needs_write_but_no_admin() {
        for kind in [ForgeKind::GitHub, ForgeKind::Gitea, ForgeKind::GitLab] {
            let needs = worker_rights(kind);
            assert!(needs.iter().all(|n| n.role == "write"));
            assert!(needs.iter().any(|n| n.right == Right::Merge));
            assert!(needs.iter().any(|n| n.right == Right::Push));
        }
        let write = missing_of(worker_rights(ForgeKind::Gitea), Permission::Write, &[]);
        assert!(write.is_empty());
        let read = missing_of(worker_rights(ForgeKind::Gitea), Permission::Read, &[]);
        assert_eq!(read.len(), worker_rights(ForgeKind::Gitea).len());
        let scopeless = missing_of(
            worker_rights(ForgeKind::Gitea),
            Permission::Admin,
            &["write:issue".to_owned()],
        );
        assert!(scopeless.iter().any(|m| m.right == Right::Labels));
        assert!(!scopeless.iter().any(|m| m.right == Right::Push));
    }

    #[test]
    fn orchestrator_needs_more_than_direct_on_every_forge() {
        for kind in [ForgeKind::GitHub, ForgeKind::Gitea, ForgeKind::GitLab] {
            let direct = required(kind, Mode::Direct);
            let orchestrator = required(kind, Mode::Orchestrator);
            assert!(direct.len() < orchestrator.len());
            assert!(
                direct
                    .iter()
                    .all(|d| orchestrator.iter().any(|o| o.right == d.right))
            );
            assert!(
                orchestrator
                    .iter()
                    .all(|n| !n.scopes.is_empty() && n.key.starts_with("rights."))
            );
        }
    }

    #[test]
    fn only_github_names_fine_grained_permissions() {
        for mode in [Mode::Direct, Mode::Orchestrator] {
            assert!(required(ForgeKind::GitHub, mode).iter().all(
                |n| !n.permissions.is_empty() && n.permissions.iter().all(|p| p.contains(": "))
            ));
            for kind in [ForgeKind::Gitea, ForgeKind::GitLab] {
                assert!(
                    required(kind, mode)
                        .iter()
                        .all(|n| n.permissions.is_empty())
                );
            }
        }
    }

    #[test]
    fn the_orchestrator_lists_repo_management_as_optional() {
        let gitea = required(ForgeKind::Gitea, Mode::Orchestrator);
        let manage = gitea
            .iter()
            .find(|n| n.right == Right::ManageRepos)
            .unwrap();
        assert!(manage.optional);
        assert_eq!(manage.scopes, ["write:organization"]);
        let github = required(ForgeKind::GitHub, Mode::Orchestrator);
        let manage = github
            .iter()
            .find(|n| n.right == Right::ManageRepos)
            .unwrap();
        assert_eq!(manage.scopes, ["delete_repo"]);
        assert_eq!(manage.permissions, ["Administration: Read and write"]);
        // GitLab's `api` covers it; working directly never creates or deletes repositories.
        assert!(
            !required(ForgeKind::GitLab, Mode::Orchestrator)
                .iter()
                .any(|n| n.optional)
        );
        for kind in [ForgeKind::GitHub, ForgeKind::Gitea, ForgeKind::GitLab] {
            assert!(!required(kind, Mode::Direct).iter().any(|n| n.optional));
            assert!(!worker_rights(kind).iter().any(|n| n.optional));
        }
        // A token without the organisation scope still has every right a repository needs.
        let lacking = ["write:organization".to_owned()];
        assert!(missing_of(gitea, Permission::Admin, &lacking).is_empty());
        let without_write = ["write:repository".to_owned()];
        let missing = missing_of(
            required(ForgeKind::Gitea, Mode::Orchestrator),
            Permission::Admin,
            &without_write,
        );
        assert!(missing.iter().any(|m| m.right == Right::Push));
    }

    #[test]
    fn release_rights_are_named_per_forge_and_stay_out_of_the_mode_check() {
        for kind in [ForgeKind::GitHub, ForgeKind::Gitea, ForgeKind::GitLab] {
            for mode in [Mode::Direct, Mode::Orchestrator] {
                assert!(
                    !required(kind, mode)
                        .iter()
                        .any(|n| n.right == Right::Releases)
                );
            }
            let needs = release_rights(kind);
            assert_eq!(
                needs.iter().map(|n| n.right).collect::<Vec<_>>(),
                [Right::Issues, Right::Releases]
            );
            assert!(needs.iter().all(|n| n.role == "write" && !n.optional));
        }
        let github = release_rights(ForgeKind::GitHub);
        assert_eq!(github[1].permissions, ["Contents: Read and write"]);
        assert_eq!(
            release_rights(ForgeKind::Gitea)[1].scopes,
            ["write:repository"]
        );
        assert_eq!(release_rights(ForgeKind::GitLab)[1].scopes, ["api"]);
        let lacking = ["write:repository".to_owned()];
        let missing = missing_of(
            release_rights(ForgeKind::Gitea),
            Permission::Write,
            &lacking,
        );
        assert_eq!(
            missing.iter().map(|m| m.right).collect::<Vec<_>>(),
            [Right::Releases]
        );
        assert!(need_text(ForgeKind::GitHub, Right::Releases).contains("Contents: Read and write"));
        assert!(need_text(ForgeKind::GitLab, Right::Releases).contains("Maintainer"));
        assert!(need_text(ForgeKind::Gitea, Right::Issues).contains("write:issue"));
    }

    #[test]
    fn repo_settings_need_the_admin_role() {
        assert!(role_holds(Permission::Admin, "admin"));
        assert!(!role_holds(Permission::Maintain, "admin"));
        assert!(role_holds(Permission::Write, "write"));
        assert!(!role_holds(Permission::Read, "write"));
        assert!(!role_holds(Permission::Unknown, "write"));
    }
}
