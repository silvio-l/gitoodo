//! Deleting a repository on its forge (removal dialog, "Auch auf der Forge löschen").
//!
//! Network code stays here, one endpoint per forge family:
//!
//! | Forge          | Endpoint                                | Needs                                  |
//! |----------------|-----------------------------------------|----------------------------------------|
//! | Forgejo, Gitea | `DELETE /api/v1/repos/{owner}/{repo}`   | scope `write:repository`, repo admin;  |
//! |                |                                         | organisation: also `write:organization`|
//! | GitHub         | `DELETE /repos/{owner}/{repo}`          | scope `delete_repo`, repo admin        |
//! | GitLab         | `DELETE /api/v4/projects/{path}`        | scope `api`, role Owner                |
//!
//! Nothing is deleted without a [`Confirmation`], which only [`confirm`] hands out for the text
//! the user typed. The token stays inside [`HttpClient`]; no type here carries or prints it.

use super::ForgeError;
use super::http::{HttpClient, Secret};
use crate::model::ForgeKind;
use reqwest::Method;
use serde::{Deserialize, Serialize};

/// Words that confirm deleting several repositories at once, in every app language. Typing the
/// number of repositories works as well.
const DELETE_WORDS: [&str; 6] = ["löschen", "delete", "删除", "हटाएँ", "eliminar", "حذف"];

/// Proof that the user typed the confirmation for exactly these repositories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation {
    names: Vec<String>,
}

impl Confirmation {
    /// Whether `full_name` is one of the confirmed repositories.
    #[must_use]
    pub fn covers(&self, full_name: &str) -> bool {
        self.names.iter().any(|n| n == full_name)
    }
}

/// The confirmation for `names` when `typed` matches: the full name `owner/repo` of a single
/// repository (exactly, case included), or for several the count or the word "löschen" (or its
/// translation). `None` for anything else and for an empty list.
#[must_use]
pub fn confirm(typed: &str, names: &[String]) -> Option<Confirmation> {
    let typed = typed.trim();
    let ok = match names {
        [] => false,
        [one] => typed == one,
        many => {
            typed == many.len().to_string()
                || DELETE_WORDS
                    .iter()
                    .any(|w| typed.to_lowercase() == w.to_lowercase())
        }
    };
    ok.then(|| Confirmation {
        names: names.to_vec(),
    })
}

/// Whether and how a deleted repository can be brought back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Restore {
    /// Forgejo and Gitea have no trash: gone at once and for good.
    Never,
    /// GitHub keeps most deleted repositories for 90 days (owner settings, "Deleted
    /// repositories"); forks and repositories with forks are not restorable.
    GithubNinetyDays,
    /// GitLab may only mark the project for deletion first (delayed deletion, by default 7 days,
    /// depending on version and instance settings); until then it can be restored.
    GitlabDelayed,
}

#[must_use]
pub const fn restore_of(kind: ForgeKind) -> Restore {
    match kind {
        ForgeKind::Gitea => Restore::Never,
        ForgeKind::GitHub => Restore::GithubNinetyDays,
        ForgeKind::GitLab => Restore::GitlabDelayed,
    }
}

/// The token scope that allows deleting on `kind`; `in_org` when an organisation owns the
/// repository. Forgejo and Gitea refuse an organisation's repository without
/// `write:organization` even when the token has `write:repository` (#978).
#[must_use]
pub const fn delete_scope(kind: ForgeKind, in_org: bool) -> &'static str {
    match kind {
        ForgeKind::Gitea if in_org => "write:organization",
        ForgeKind::Gitea => "write:repository",
        ForgeKind::GitHub => "delete_repo",
        ForgeKind::GitLab => "api",
    }
}

/// Whether someone other than `login` owns `full_name` (`owner/repo`): on Forgejo and Gitea
/// that is an organisation, since only owners, organisation owners and site administrators may
/// delete.
fn owned_by_other(full_name: &str, login: &str) -> bool {
    full_name
        .split_once('/')
        .is_some_and(|(owner, _)| !owner.eq_ignore_ascii_case(login))
}

/// The repository role that allows deleting on `kind`.
#[must_use]
pub const fn delete_role(kind: ForgeKind) -> &'static str {
    match kind {
        ForgeKind::Gitea | ForgeKind::GitHub => "admin",
        ForgeKind::GitLab => "owner",
    }
}

/// One right the connected account lacks for the delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MissingRight {
    /// The token lacks this scope.
    Scope { scope: String },
    /// The account's role on the repository is too low; `role` is the one needed.
    Role { role: String },
}

/// What the forge says about deleting one repository with the connected token. Read only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeleteCheck {
    pub full_name: String,
    /// The user the token belongs to.
    pub login: String,
    /// Rights the token or the user lack; empty when the delete may go through.
    pub missing: Vec<MissingRight>,
    /// The forge does not reveal the token's scopes beforehand (Forgejo/Gitea, GitHub
    /// fine-grained tokens, older GitLab); it answers at the delete. `scope` names what it needs.
    pub scope_unknown: bool,
    pub scope: &'static str,
    pub restore: Restore,
    /// The repository was not found with this token.
    pub not_found: bool,
}

/// How one delete ended. Never carries the token or the forge's raw answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum DeleteOutcome {
    /// Deleted; on GitLab possibly only marked for deletion (`pending`).
    Deleted {
        pending: bool,
    },
    /// Refused before any request: no matching confirmation.
    NotConfirmed,
    MissingScope {
        scope: String,
    },
    MissingRole {
        role: String,
    },
    NotFound,
    /// 401: the token is invalid or expired.
    TokenRejected,
    /// Refused by the caller before any request: the account is a worker account, which never
    /// deletes repositories.
    WorkerAccount,
    /// Anything else; `category` is [`ForgeError::category`].
    Failed {
        category: String,
    },
}

impl DeleteOutcome {
    /// Stable name for logs and the audit record.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Deleted { .. } => "deleted",
            Self::NotConfirmed => "not_confirmed",
            Self::MissingScope { .. } => "missing_scope",
            Self::MissingRole { .. } => "missing_role",
            Self::NotFound => "not_found",
            Self::TokenRejected => "token_rejected",
            Self::WorkerAccount => "worker_account",
            Self::Failed { .. } => "failed",
        }
    }
}

#[derive(Deserialize, Default)]
struct Permissions {
    #[serde(default)]
    admin: bool,
}

#[derive(Deserialize)]
struct RepoDto {
    #[serde(default)]
    permissions: Option<Permissions>,
}

#[derive(Deserialize)]
struct AccessDto {
    access_level: u32,
}

#[derive(Deserialize, Default)]
struct ProjectPermissions {
    #[serde(default)]
    project_access: Option<AccessDto>,
    #[serde(default)]
    group_access: Option<AccessDto>,
}

#[derive(Deserialize)]
struct ProjectDto {
    #[serde(default)]
    permissions: Option<ProjectPermissions>,
}

#[derive(Deserialize)]
struct UserDto {
    // Forgejo and Gitea send both `login` and `username`; an alias would reject that reply as a
    // duplicate field, so each is read on its own (GitLab sends only `username`).
    #[serde(default)]
    login: Option<String>,
    #[serde(default)]
    username: Option<String>,
}

#[derive(Deserialize)]
struct PatDto {
    #[serde(default)]
    scopes: Vec<String>,
}

/// GitLab's access level of an Owner.
const GITLAB_OWNER: u32 = 50;

/// Talks to one forge account for the delete; built from the account's own token (never a
/// worker account's, the app makes sure of that).
pub struct RepoDeleter {
    http: HttpClient,
    kind: ForgeKind,
}

impl RepoDeleter {
    /// # Errors
    /// `InvalidBaseUrl` for a bad address, `Unauthorized` for a token that cannot be sent.
    pub fn new(kind: ForgeKind, base_url: &str, token: &str) -> Result<Self, ForgeError> {
        let http = match kind {
            ForgeKind::Gitea => HttpClient::new(
                base_url,
                "Authorization",
                Secret::new(format!("token {token}")),
            )?,
            ForgeKind::GitHub => HttpClient::new(
                &super::github::api_root(base_url),
                "Authorization",
                Secret::new(format!("Bearer {token}")),
            )?
            .with_extra_headers(&[
                ("Accept", "application/vnd.github+json"),
                ("X-GitHub-Api-Version", super::github::API_VERSION),
            ]),
            ForgeKind::GitLab => HttpClient::new(base_url, "PRIVATE-TOKEN", Secret::new(token))?,
        };
        Ok(Self { http, kind })
    }

    fn url(&self, segments: &[&str]) -> url::Url {
        let mut all: Vec<&str> = match self.kind {
            ForgeKind::Gitea => vec!["api", "v1"],
            ForgeKind::GitHub => Vec::new(),
            ForgeKind::GitLab => vec!["api", "v4"],
        };
        all.extend_from_slice(segments);
        self.http.endpoint(&all, &[])
    }

    /// The repository's own endpoint; GitLab takes the whole path as one (encoded) segment.
    fn repo_url(&self, full_name: &str) -> Result<url::Url, ForgeError> {
        let (owner, name) = full_name.split_once('/').ok_or(ForgeError::NotFound)?;
        Ok(match self.kind {
            ForgeKind::GitLab => self.url(&["projects", full_name]),
            _ => self.url(&["repos", owner, name]),
        })
    }

    async fn login(&self) -> Result<String, ForgeError> {
        let reply = self
            .http
            .send(Method::GET, self.url(&["user"]), None)
            .await?;
        let user = reply.json::<UserDto>()?;
        user.login
            .or(user.username)
            .ok_or_else(|| ForgeError::Decode("user without login".to_owned()))
    }

    /// Whether the user holds the role that may delete, or `None` when the repo is not found.
    async fn has_role(&self, full_name: &str) -> Result<Option<bool>, ForgeError> {
        let reply = match self
            .http
            .send(Method::GET, self.repo_url(full_name)?, None)
            .await
        {
            Ok(reply) => reply,
            Err(ForgeError::NotFound) => return Ok(None),
            Err(other) => return Err(other),
        };
        Ok(Some(match self.kind {
            ForgeKind::GitLab => {
                let p = reply.json::<ProjectDto>()?.permissions.unwrap_or_default();
                let level = [p.project_access, p.group_access]
                    .into_iter()
                    .flatten()
                    .map(|a| a.access_level)
                    .max()
                    .unwrap_or(0);
                level >= GITLAB_OWNER
            }
            _ => {
                reply
                    .json::<RepoDto>()?
                    .permissions
                    .unwrap_or_default()
                    .admin
            }
        }))
    }

    /// The delete scopes the token lacks: `Some(list)` where the forge tells, `None` where it
    /// does not. Forgejo/Gitea are asked with refused writes ([`super::gitea::write_probe`]):
    /// `write:repository` always, `write:organization` for an organisation's repository.
    async fn lacking_scopes(&self, in_org: bool) -> Result<Option<Vec<String>>, ForgeError> {
        if self.kind != ForgeKind::Gitea {
            return Ok(self.has_scope().await?.map(|has| {
                if has {
                    Vec::new()
                } else {
                    vec![delete_scope(self.kind, in_org).to_owned()]
                }
            }));
        }
        let mut lacking = Vec::new();
        for (scope, path) in super::gitea::WRITE_PROBES {
            if scope == "write:organization" && !in_org {
                continue;
            }
            match super::gitea::write_probe(&self.http, self.url(path)).await? {
                Some(true) => {}
                Some(false) => lacking.push(scope.to_owned()),
                None => return Ok(None),
            }
        }
        Ok(Some(lacking))
    }

    /// The delete scope on GitHub and GitLab: `Some(true/false)` where the forge tells, `None`
    /// where it does not.
    async fn has_scope(&self) -> Result<Option<bool>, ForgeError> {
        match self.kind {
            ForgeKind::Gitea => Ok(None),
            ForgeKind::GitHub => {
                let reply = self
                    .http
                    .send(Method::GET, self.url(&["user"]), None)
                    .await?;
                // Classic tokens list their scopes; fine-grained tokens and apps send no header.
                Ok(reply
                    .headers
                    .get("x-oauth-scopes")
                    .and_then(|v| v.to_str().ok())
                    .map(|granted| granted.split(',').any(|s| s.trim() == "delete_repo")))
            }
            ForgeKind::GitLab => {
                match self
                    .http
                    .send(
                        Method::GET,
                        self.url(&["personal_access_tokens", "self"]),
                        None,
                    )
                    .await
                {
                    Ok(reply) => Ok(Some(
                        reply.json::<PatDto>()?.scopes.iter().any(|s| s == "api"),
                    )),
                    // Before GitLab 15.5, or not a personal token: the delete will tell.
                    Err(ForgeError::NotFound) => Ok(None),
                    Err(other) => Err(other),
                }
            }
        }
    }

    /// What the forge says about deleting `full_name` with this token. Reads only.
    ///
    /// # Errors
    /// The forge cannot be asked (token rejected, unreachable, ...).
    pub async fn check(&self, full_name: &str) -> Result<DeleteCheck, ForgeError> {
        let login = self.login().await?;
        let in_org = owned_by_other(full_name, &login);
        let role = self.has_role(full_name).await?;
        let lacking = self.lacking_scopes(in_org).await?;
        let mut missing: Vec<MissingRight> = lacking
            .iter()
            .flatten()
            .map(|scope| MissingRight::Scope {
                scope: scope.clone(),
            })
            .collect();
        if role == Some(false) {
            missing.push(MissingRight::Role {
                role: delete_role(self.kind).to_owned(),
            });
        }
        Ok(DeleteCheck {
            full_name: full_name.to_owned(),
            login,
            missing,
            scope_unknown: lacking.is_none(),
            scope: delete_scope(self.kind, in_org),
            restore: restore_of(self.kind),
            not_found: role.is_none(),
        })
    }

    /// Deletes `full_name` when `confirmation` covers it; without one no request is sent.
    pub async fn delete(
        &self,
        full_name: &str,
        confirmation: Option<&Confirmation>,
    ) -> DeleteOutcome {
        if !confirmation.is_some_and(|c| c.covers(full_name)) {
            return DeleteOutcome::NotConfirmed;
        }
        let url = match self.repo_url(full_name) {
            Ok(url) => url,
            Err(_) => return DeleteOutcome::NotFound,
        };
        // One attempt (no retry policy is set): a delete is never repeated on its own.
        match self
            .http
            .send_unchecked(Method::DELETE, url, None, &[])
            .await
        {
            Ok((status, reply)) => self.outcome(status, &reply.headers, &reply.text()),
            Err(err) => self.error_outcome(err),
        }
    }

    fn outcome(
        &self,
        status: reqwest::StatusCode,
        headers: &reqwest::header::HeaderMap,
        body: &str,
    ) -> DeleteOutcome {
        match super::http::classify_status(status, headers, body) {
            None => DeleteOutcome::Deleted {
                // GitLab answers 202 Accepted when it only marks the project for deletion.
                pending: self.kind == ForgeKind::GitLab && status == reqwest::StatusCode::ACCEPTED,
            },
            Some(err) => self.error_outcome(err),
        }
    }

    fn error_outcome(&self, err: ForgeError) -> DeleteOutcome {
        match err {
            ForgeError::Forbidden {
                missing_scope: Some(scope),
            } => DeleteOutcome::MissingScope { scope },
            // GitHub answers a missing scope and a missing admin role alike ("Must have admin
            // rights"); a named scope came above, so a bare 403 is the role.
            ForgeError::Forbidden {
                missing_scope: None,
            } => DeleteOutcome::MissingRole {
                role: delete_role(self.kind).to_owned(),
            },
            ForgeError::NotFound => DeleteOutcome::NotFound,
            ForgeError::Unauthorized => DeleteOutcome::TokenRejected,
            other => DeleteOutcome::Failed {
                category: other.category().to_owned(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_single_repo_needs_its_exact_full_name() {
        let one = names(&["acme/app"]);
        assert!(confirm("acme/app", &one).is_some());
        assert!(confirm("  acme/app ", &one).is_some());
        assert!(confirm("acme/App", &one).is_none());
        assert!(confirm("app", &one).is_none());
        assert!(confirm("löschen", &one).is_none());
        assert!(confirm("1", &one).is_none());
        assert!(confirm("", &one).is_none());
    }

    #[test]
    fn several_repos_need_the_count_or_the_word() {
        let two = names(&["acme/a", "acme/b"]);
        assert!(confirm("2", &two).is_some());
        assert!(confirm("löschen", &two).is_some());
        assert!(confirm("LÖSCHEN", &two).is_some());
        assert!(confirm("delete", &two).is_some());
        assert!(confirm("3", &two).is_none());
        assert!(confirm("acme/a", &two).is_none());
        assert!(confirm("anything", &[]).is_none());
        let c = confirm("2", &two).unwrap();
        assert!(c.covers("acme/b"));
        assert!(!c.covers("acme/c"));
    }

    #[test]
    fn rights_and_restore_per_forge() {
        assert_eq!(delete_scope(ForgeKind::Gitea, false), "write:repository");
        assert_eq!(delete_scope(ForgeKind::Gitea, true), "write:organization");
        assert_eq!(delete_scope(ForgeKind::GitHub, true), "delete_repo");
        assert_eq!(delete_scope(ForgeKind::GitLab, true), "api");
        assert!(owned_by_other("acme/app", "silvio"));
        assert!(!owned_by_other("Silvio/app", "silvio"));
        assert_eq!(delete_role(ForgeKind::GitLab), "owner");
        assert_eq!(restore_of(ForgeKind::Gitea), Restore::Never);
        assert_eq!(restore_of(ForgeKind::GitHub), Restore::GithubNinetyDays);
        assert_eq!(restore_of(ForgeKind::GitLab), Restore::GitlabDelayed);
    }
}
