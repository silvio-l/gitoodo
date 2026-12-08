//! Setting up the orchestrator's worker account through the forge API (#764).
//!
//! With an administrator's token Gitoodo can create the worker account itself on Forgejo/Gitea and
//! self-managed GitLab: the account, its write access to the activated repositories, its token
//! with exactly the worker rights ([`super::rights::worker_rights`]) and, where branch protection
//! asks for it, the permission to merge. GitHub has no API to create accounts; there Gitoodo only
//! gives a connected worker account access (invitation from the user's account, accepted with the
//! worker's token).
//!
//! Every step is idempotent: what exists already is left as it is, so a failed run is simply run
//! again. Nothing here logs or returns a credential: the generated password lives in a
//! [`Secret`] for the length of one call and is never stored or shown, and the created token is
//! returned as a [`Secret`] for the caller to put into the system store.

use std::future::Future;

use base64::Engine as _;
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde_json::{Value, json};

use super::ForgeError;
use super::RetryPolicy;
use super::http::{HttpClient, Secret};
use crate::model::ForgeKind;

/// Full name (Forgejo/Gitea) of an account Gitoodo created; marks it as safe to resume.
pub const MARKER_NAME: &str = "Gitoodo worker";
/// Admin note (GitLab) of an account Gitoodo created; marks it as safe to resume.
pub const MARKER_NOTE: &str = "Created by Gitoodo as worker account (#764)";

/// Longest login offered or accepted (Forgejo/Gitea allow 40 characters).
const MAX_LOGIN: usize = 39;
/// Days until a GitLab token expires (GitLab caps the lifetime at a year by default).
const GITLAB_TOKEN_DAYS: i64 = 364;

/// Why the automatic setup is not offered for a forge account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unavailable {
    /// The forge has no API to create accounts (GitHub).
    Forge,
    /// The connected account is no site administrator (always so on codeberg.org or gitlab.com).
    NotAdmin,
    /// The account is an administrator, but its token lacks the admin scope (Forgejo/Gitea
    /// `write:admin`; GitLab `api`, plus `admin_mode` where admin mode is on).
    NoAdminScope,
}

/// What the connected (own) account may do, read without writing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminProbe {
    pub login: String,
    /// The account's own e-mail address, when the forge reports it.
    pub email: Option<String>,
    /// `None`: the worker account can be created automatically.
    pub unavailable: Option<Unavailable>,
}

/// Who holds a login on the forge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginState {
    Free,
    /// An account Gitoodo created earlier (marked): the setup resumes with it.
    Ours,
    /// Somebody else's account: never touched.
    Taken,
}

/// Result of one step for one repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoStatus {
    /// Changed now.
    Done,
    /// Nothing to do: already so.
    Unchanged,
    /// Gitoodo cannot do it; `detail` names what is left for the user.
    Manual,
    /// The forge refused or failed; `detail` holds its reason (no credentials).
    Failed,
}

/// One repository's outcome of a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoResult {
    pub repo: String,
    pub status: RepoStatus,
    /// Done: what was granted (`write`, `developer`, `maintainer`, `invited`, `merge`).
    /// Manual: what is left (`accept_invitation`, `merge_nobody`, `merge_rule`).
    /// Failed: the error text.
    pub detail: Option<String>,
}

impl RepoResult {
    fn new(repo: &str, status: RepoStatus, detail: Option<&str>) -> Self {
        Self {
            repo: repo.to_owned(),
            status,
            detail: detail.map(str::to_owned),
        }
    }

    fn failed(repo: &str, err: &ForgeError) -> Self {
        Self::new(repo, RepoStatus::Failed, Some(&err.to_string()))
    }
}

/// The token scopes of a worker account created by Gitoodo: the worker rights of the guide
/// (`rights::worker_rights`) plus reading the own user. GitHub tokens are never created here.
#[must_use]
pub fn worker_token_scopes(kind: ForgeKind) -> Vec<&'static str> {
    match kind {
        ForgeKind::Gitea => vec!["read:user", "write:repository", "write:issue"],
        ForgeKind::GitLab => vec!["api"],
        ForgeKind::GitHub => Vec::new(),
    }
}

/// A login the forges accept: letters, digits and `-`, `_`, `.`, starting and ending with a letter
/// or digit, no two special characters in a row, at most 39 characters, not ending in `.git` or
/// `.atom` (GitLab).
#[must_use]
pub fn valid_login(login: &str) -> bool {
    let bytes = login.as_bytes();
    let special = |b: u8| matches!(b, b'-' | b'_' | b'.');
    !bytes.is_empty()
        && bytes.len() <= MAX_LOGIN
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || special(*b))
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && !bytes.windows(2).any(|w| special(w[0]) && special(w[1]))
        && !login.to_ascii_lowercase().ends_with(".git")
        && !login.to_ascii_lowercase().ends_with(".atom")
}

/// A plausible e-mail address: one `@`, a local part, a domain with a dot, no blanks.
#[must_use]
pub fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email.chars().any(char::is_whitespace)
}

/// The login offered for the worker account: `gitoodo-worker`, the same on every forge, so the
/// account reads as Gitoodo's worker in every list and is not tied to the owner's name.
pub const DEFAULT_LOGIN: &str = "gitoodo-worker";

/// The e-mail offered for the worker account: a plus address of the user's own address
/// (`me+gitoodo@example.org`). `None` for no-reply or unknown addresses: the user types one in,
/// Gitoodo never makes up a domain.
#[must_use]
pub fn default_email(own: Option<&str>) -> Option<String> {
    let own = own?.trim();
    if !valid_email(own) {
        return None;
    }
    let lower = own.to_ascii_lowercase();
    if lower.contains("noreply") || lower.contains("no-reply") {
        return None;
    }
    let (local, domain) = own.split_once('@')?;
    let local = local.split('+').next().unwrap_or(local);
    (!local.is_empty()).then(|| format!("{local}+gitoodo@{domain}"))
}

/// A strong random password: 40 characters from a 64-character alphabet (240 bits) plus one of
/// each class a password policy might ask for. Held only in a [`Secret`].
fn random_password() -> Result<Secret, ForgeError> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = [0u8; 40];
    getrandom::fill(&mut bytes)
        .map_err(|_| ForgeError::Decode("the system random generator failed".into()))?;
    let mut out: String = bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(b & 63)]))
        .collect();
    out.push_str("Aa1!");
    Ok(Secret::new(out))
}

/// The admin and access calls for one forge, made with the user's own token.
pub struct Provisioner {
    http: HttpClient,
    kind: ForgeKind,
    base_url: String,
}

impl Provisioner {
    /// `token` is the user's own token (an administrator's for creating accounts).
    ///
    /// # Errors
    /// `InvalidBaseUrl` for a bad address.
    pub fn new(kind: ForgeKind, base_url: &str, token: &str) -> Result<Self, ForgeError> {
        let http = match kind {
            ForgeKind::Gitea => HttpClient::new(
                base_url,
                "Authorization",
                Secret::new(format!("token {token}")),
            )?,
            ForgeKind::GitLab => HttpClient::new(base_url, "PRIVATE-TOKEN", Secret::new(token))?,
            ForgeKind::GitHub => HttpClient::new(
                &super::github::api_root(base_url),
                "Authorization",
                Secret::new(format!("Bearer {token}")),
            )?
            .with_extra_headers(&[
                ("Accept", "application/vnd.github+json"),
                ("X-GitHub-Api-Version", super::github::API_VERSION),
            ]),
        };
        Ok(Self {
            http: http.with_retry(RetryPolicy::standard()),
            kind,
            base_url: base_url.to_owned(),
        })
    }

    /// Repeat transient failures according to `retry` (tests use a single attempt).
    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.http = self.http.with_retry(retry);
        self
    }

    fn url(&self, segments: &[&str], query: &[(&str, String)]) -> url::Url {
        let mut parts: Vec<&str> = match self.kind {
            ForgeKind::Gitea => vec!["api", "v1"],
            ForgeKind::GitLab => vec!["api", "v4"],
            ForgeKind::GitHub => Vec::new(),
        };
        parts.extend_from_slice(segments);
        self.http.endpoint(&parts, query)
    }

    async fn get(&self, segments: &[&str], query: &[(&str, String)]) -> Result<Value, ForgeError> {
        self.http
            .send(Method::GET, self.url(segments, query), None)
            .await?
            .json()
    }

    async fn send(
        &self,
        method: Method,
        segments: &[&str],
        body: &Value,
    ) -> Result<super::http::Reply, ForgeError> {
        self.http
            .send(method, self.url(segments, &[]), Some(body))
            .await
    }

    /// Whether the own account can create the worker account here. Reads only.
    ///
    /// # Errors
    /// The forge error when the token is invalid or the forge fails.
    pub async fn probe(&self) -> Result<AdminProbe, ForgeError> {
        let user = self.get(&["user"], &[]).await?;
        let login = user[if self.kind == ForgeKind::GitLab {
            "username"
        } else {
            "login"
        }]
        .as_str()
        .ok_or_else(|| ForgeError::Decode("user answer without a login".into()))?
        .to_owned();
        let email = user["email"]
            .as_str()
            .filter(|e| !e.is_empty())
            .map(str::to_owned);
        let admin = user["is_admin"].as_bool() == Some(true);
        let unavailable = match self.kind {
            ForgeKind::GitHub => Some(Unavailable::Forge),
            _ if !admin => Some(Unavailable::NotAdmin),
            ForgeKind::Gitea => self.gitea_admin_scope().await?,
            ForgeKind::GitLab => self.gitlab_admin_scope().await?,
        };
        Ok(AdminProbe {
            login,
            email,
            unavailable,
        })
    }

    /// Reading the user list needs the admin scope; writing cannot be probed without writing, a
    /// read-only admin token fails later with the forge's 403.
    async fn gitea_admin_scope(&self) -> Result<Option<Unavailable>, ForgeError> {
        match self
            .get(&["admin", "users"], &[("limit", "1".to_owned())])
            .await
        {
            Ok(_) => Ok(None),
            Err(ForgeError::Forbidden { .. } | ForgeError::Unauthorized) => {
                Ok(Some(Unavailable::NoAdminScope))
            }
            Err(err) => Err(err),
        }
    }

    /// The token needs `api`; with admin mode on, admin calls also need `admin_mode`, which the
    /// read of the instance settings reveals.
    async fn gitlab_admin_scope(&self) -> Result<Option<Unavailable>, ForgeError> {
        match self.get(&["personal_access_tokens", "self"], &[]).await {
            Ok(pat) => {
                let scopes = pat["scopes"].as_array().cloned().unwrap_or_default();
                if !scopes.iter().any(|s| s.as_str() == Some("api")) {
                    return Ok(Some(Unavailable::NoAdminScope));
                }
            }
            // Older GitLab or no personal token: the settings read below decides.
            Err(ForgeError::NotFound) => {}
            Err(err) => return Err(err),
        }
        match self.get(&["application", "settings"], &[]).await {
            Ok(_) => Ok(None),
            Err(ForgeError::Forbidden { .. } | ForgeError::Unauthorized) => {
                Ok(Some(Unavailable::NoAdminScope))
            }
            Err(err) => Err(err),
        }
    }

    /// GitLab's numeric id of `login` and whether Gitoodo created that account.
    async fn gitlab_user(&self, login: &str) -> Result<Option<(u64, bool)>, ForgeError> {
        let found = self
            .get(&["users"], &[("username", login.to_owned())])
            .await?;
        let Some(id) = found
            .as_array()
            .and_then(|a| a.first())
            .and_then(|u| u["id"].as_u64())
        else {
            return Ok(None);
        };
        let user = self.get(&["users", &id.to_string()], &[]).await?;
        Ok(Some((id, user["note"].as_str() == Some(MARKER_NOTE))))
    }

    /// Who holds `login` on the forge. Reads only.
    ///
    /// # Errors
    /// The forge error when it fails; GitHub has no such check (`Rejected`).
    pub async fn login_state(&self, login: &str) -> Result<LoginState, ForgeError> {
        match self.kind {
            ForgeKind::Gitea => match self.get(&["users", login], &[]).await {
                Ok(user) => Ok(if user["full_name"].as_str() == Some(MARKER_NAME) {
                    LoginState::Ours
                } else {
                    LoginState::Taken
                }),
                Err(ForgeError::NotFound) => Ok(LoginState::Free),
                Err(err) => Err(err),
            },
            ForgeKind::GitLab => Ok(match self.gitlab_user(login).await? {
                None => LoginState::Free,
                Some((_, true)) => LoginState::Ours,
                Some((_, false)) => LoginState::Taken,
            }),
            ForgeKind::GitHub => Err(no_account_api()),
        }
    }

    /// Creates the worker account `login` with `email`, or resumes the one Gitoodo created
    /// earlier. Returns `true` when it was created now. Its password is random and never kept;
    /// it cannot sign in interactively unless an administrator resets it.
    ///
    /// # Errors
    /// `Rejected` (409) for a login somebody else holds; the forge error otherwise.
    pub async fn ensure_user(&self, login: &str, email: &str) -> Result<bool, ForgeError> {
        match self.login_state(login).await? {
            LoginState::Ours => return Ok(false),
            LoginState::Taken => return Err(login_taken()),
            LoginState::Free => {}
        }
        match self.kind {
            ForgeKind::Gitea => {
                let password = random_password()?;
                let body = json!({
                    "username": login,
                    "email": email,
                    "full_name": MARKER_NAME,
                    "password": password.expose(),
                    "must_change_password": false,
                    "send_notify": false,
                    // Sees only the repositories it is added to.
                    "restricted": true,
                });
                self.send(Method::POST, &["admin", "users"], &body)
                    .await
                    .map_err(|e| scrub(&password, e))?;
            }
            ForgeKind::GitLab => {
                let body = json!({
                    "username": login,
                    "name": login,
                    "email": email,
                    // GitLab sets a password nobody knows; no confirmation mail is needed.
                    "force_random_password": true,
                    "skip_confirmation": true,
                    // Only the projects it is a member of; no own projects or groups.
                    "external": true,
                    "projects_limit": 0,
                    "can_create_group": false,
                    "note": MARKER_NOTE,
                });
                self.send(Method::POST, &["users"], &body).await?;
            }
            ForgeKind::GitHub => return Err(no_account_api()),
        }
        Ok(true)
    }

    /// Creates the worker account's token with [`worker_token_scopes`]. Only for an account
    /// Gitoodo created ([`LoginState::Ours`]).
    ///
    /// Forgejo/Gitea only issue tokens to a password login of the account itself (basic auth;
    /// `Sudo` does not apply to the token endpoint): the admin sets a fresh random password, the
    /// token is created with it once, and the password is replaced by another random one nobody
    /// knows. GitLab's admin API creates the token directly (expiring in a year).
    ///
    /// # Errors
    /// `Rejected` (409) for an account Gitoodo did not create; the forge error otherwise.
    pub async fn create_token(&self, login: &str, name: &str) -> Result<Secret, ForgeError> {
        match self.kind {
            ForgeKind::Gitea => {
                if self.login_state(login).await? != LoginState::Ours {
                    return Err(login_taken());
                }
                let password = random_password()?;
                self.set_password(login, &password).await?;
                let token = self.gitea_token(login, &password, name).await;
                // Whatever happened, the password used for the token is not left behind.
                if let Err(err) = self.set_password(login, &random_password()?).await {
                    tracing::warn!(
                        event = "worker_password_rotate_failed",
                        error = err.category(),
                        "the one-time password could not be replaced"
                    );
                }
                token
            }
            ForgeKind::GitLab => {
                let (id, ours) = self.gitlab_user(login).await?.ok_or(ForgeError::NotFound)?;
                if !ours {
                    return Err(login_taken());
                }
                let expires = (time::OffsetDateTime::now_utc()
                    + time::Duration::days(GITLAB_TOKEN_DAYS))
                .date();
                let body = json!({
                    "name": name,
                    "scopes": worker_token_scopes(ForgeKind::GitLab),
                    "expires_at": expires.to_string(),
                });
                let reply: Value = self
                    .send(
                        Method::POST,
                        &["users", &id.to_string(), "personal_access_tokens"],
                        &body,
                    )
                    .await?
                    .json()?;
                token_of(&reply, "token")
            }
            ForgeKind::GitHub => Err(no_account_api()),
        }
    }

    async fn set_password(&self, login: &str, password: &Secret) -> Result<(), ForgeError> {
        let body = json!({
            // Older Forgejo/Gitea require both for a local account.
            "login_name": login,
            "source_id": 0,
            "password": password.expose(),
            "must_change_password": false,
        });
        self.send(Method::PATCH, &["admin", "users", login], &body)
            .await
            .map(|_| ())
            .map_err(|e| scrub(password, e))
    }

    async fn gitea_token(
        &self,
        login: &str,
        password: &Secret,
        name: &str,
    ) -> Result<Secret, ForgeError> {
        let basic = base64::engine::general_purpose::STANDARD
            .encode(format!("{login}:{}", password.expose()));
        let http = HttpClient::new(
            &self.base_url,
            "Authorization",
            Secret::new(format!("Basic {basic}")),
        )?;
        let body = json!({"name": name, "scopes": worker_token_scopes(ForgeKind::Gitea)});
        let url = http.endpoint(&["api", "v1", "users", login, "tokens"], &[]);
        let reply: Value = http
            .send(Method::POST, url, Some(&body))
            .await
            .map_err(|e| scrub(password, e))?
            .json()?;
        token_of(&reply, "sha1")
    }

    /// Gives `login` write access to every repository in `repos` (full names), one after the
    /// other; a failure does not stop the others. Forgejo/Gitea: collaborator with write, also
    /// in organisation repositories (no team is created or changed). GitLab: Developer, or
    /// Maintainer where only maintainers may merge into the protected default branch. GitHub:
    /// an invitation with push, which the worker accepts ([`accept_invitations`]).
    pub async fn grant_all(&self, repos: &[String], login: &str) -> Vec<RepoResult> {
        let gitlab_id = if self.kind == ForgeKind::GitLab {
            match self.gitlab_user(login).await {
                Ok(Some((id, _))) => Some(id),
                Ok(None) => {
                    return repos
                        .iter()
                        .map(|r| RepoResult::failed(r, &ForgeError::NotFound))
                        .collect();
                }
                Err(err) => return repos.iter().map(|r| RepoResult::failed(r, &err)).collect(),
            }
        } else {
            None
        };
        let mut out = Vec::with_capacity(repos.len());
        for repo in repos {
            let result = match gitlab_id {
                Some(id) => self.grant_gitlab(repo, id).await,
                None => self.grant_collaborator(repo, login).await,
            };
            out.push(result.unwrap_or_else(|err| RepoResult::failed(repo, &err)));
        }
        out
    }

    async fn grant_collaborator(&self, repo: &str, login: &str) -> Result<RepoResult, ForgeError> {
        let (owner, name) = repo.split_once('/').ok_or(ForgeError::NotFound)?;
        let current = self
            .get(
                &["repos", owner, name, "collaborators", login, "permission"],
                &[],
            )
            .await
            .ok();
        let role = current
            .as_ref()
            .and_then(|v| v["permission"].as_str())
            .unwrap_or("none");
        if matches!(role, "write" | "admin" | "maintain" | "owner") {
            return Ok(RepoResult::new(repo, RepoStatus::Unchanged, Some("write")));
        }
        let permission = if self.kind == ForgeKind::GitHub {
            "push"
        } else {
            "write"
        };
        let reply = self
            .send(
                Method::PUT,
                &["repos", owner, name, "collaborators", login],
                &json!({ "permission": permission }),
            )
            .await?;
        // GitHub: 201 with an invitation body, 204 when added at once (e.g. an org member).
        let invited = self.kind == ForgeKind::GitHub && reply.json::<Value>().is_ok();
        Ok(RepoResult::new(
            repo,
            RepoStatus::Done,
            Some(if invited { "invited" } else { "write" }),
        ))
    }

    /// The access level the worker needs in a GitLab project: Developer (30), or Maintainer (40)
    /// when only maintainers may merge into the protected default branch. `None` when nobody may
    /// merge there.
    async fn gitlab_level(&self, project: &str) -> Result<Option<u64>, ForgeError> {
        let found = self.get(&["projects", project], &[]).await?;
        let Some(branch) = found["default_branch"].as_str() else {
            return Ok(Some(30));
        };
        let rule = match self
            .get(&["projects", project, "protected_branches", branch], &[])
            .await
        {
            Ok(rule) => rule,
            Err(ForgeError::NotFound) => return Ok(Some(30)),
            Err(err) => return Err(err),
        };
        let levels: Vec<u64> = rule["merge_access_levels"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|l| l["access_level"].as_u64())
                    .collect()
            })
            .unwrap_or_default();
        Ok(if levels.iter().any(|l| (1..=30).contains(l)) {
            Some(30)
        } else if levels.iter().any(|l| *l >= 40) {
            Some(40)
        } else {
            None
        })
    }

    async fn grant_gitlab(&self, project: &str, id: u64) -> Result<RepoResult, ForgeError> {
        let needed = self.gitlab_level(project).await?.unwrap_or(30);
        let label = if needed >= 40 {
            "maintainer"
        } else {
            "developer"
        };
        let user = id.to_string();
        let effective = match self
            .get(&["projects", project, "members", "all", &user], &[])
            .await
        {
            Ok(member) => member["access_level"].as_u64(),
            Err(ForgeError::NotFound) => None,
            Err(err) => return Err(err),
        };
        if effective.is_some_and(|level| level >= needed) {
            return Ok(RepoResult::new(project, RepoStatus::Unchanged, Some(label)));
        }
        let direct = match self
            .get(&["projects", project, "members", &user], &[])
            .await
        {
            Ok(_) => true,
            Err(ForgeError::NotFound) => false,
            Err(err) => return Err(err),
        };
        if direct {
            self.send(
                Method::PUT,
                &["projects", project, "members", &user],
                &json!({ "access_level": needed }),
            )
            .await?;
        } else {
            self.send(
                Method::POST,
                &["projects", project, "members"],
                &json!({ "user_id": id, "access_level": needed }),
            )
            .await?;
        }
        Ok(RepoResult::new(project, RepoStatus::Done, Some(label)))
    }

    /// Lets `login` merge into the protected default branch of every repository in `repos`
    /// where the forge's rule restricts merging. Forgejo/Gitea: adds it to the rule's merge
    /// allowlist. GitLab: the role from [`Self::grant_all`] already covers it; a branch nobody may
    /// merge into is left to the user. GitHub: left to the user (rulesets).
    pub async fn allow_merge_all(&self, repos: &[String], login: &str) -> Vec<RepoResult> {
        let mut out = Vec::with_capacity(repos.len());
        for repo in repos {
            let result = match self.kind {
                ForgeKind::Gitea => self.allow_merge_gitea(repo, login).await,
                ForgeKind::GitLab => match self.gitlab_level(repo).await {
                    Ok(Some(_)) => Ok(RepoResult::new(repo, RepoStatus::Unchanged, None)),
                    Ok(None) => Ok(RepoResult::new(
                        repo,
                        RepoStatus::Manual,
                        Some("merge_nobody"),
                    )),
                    Err(err) => Err(err),
                },
                ForgeKind::GitHub => Ok(RepoResult::new(
                    repo,
                    RepoStatus::Manual,
                    Some("merge_rule"),
                )),
            };
            out.push(result.unwrap_or_else(|err| RepoResult::failed(repo, &err)));
        }
        out
    }

    async fn allow_merge_gitea(&self, repo: &str, login: &str) -> Result<RepoResult, ForgeError> {
        let (owner, name) = repo.split_once('/').ok_or(ForgeError::NotFound)?;
        let found = self.get(&["repos", owner, name], &[]).await?;
        // No default branch (an empty repository): there is no branch whose protection could
        // keep the worker out, and no name is guessed (#2711).
        let Some(branch) = found["default_branch"]
            .as_str()
            .filter(|b| !b.trim().is_empty())
            .map(str::to_owned)
        else {
            return Ok(RepoResult::new(repo, RepoStatus::Unchanged, None));
        };
        let rules = self
            .get(&["repos", owner, name, "branch_protections"], &[])
            .await?;
        let rule_name = |r: &Value| {
            r["rule_name"]
                .as_str()
                .or_else(|| r["branch_name"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let rule = rules.as_array().and_then(|all| {
            all.iter().find(|r| rule_name(r) == branch).or_else(|| {
                all.iter().find(|r| {
                    let n = rule_name(r);
                    super::glob::is_pattern(&n) && super::glob::matches(&n, &branch, Some('/'))
                })
            })
        });
        let Some(rule) = rule else {
            return Ok(RepoResult::new(repo, RepoStatus::Unchanged, None));
        };
        if rule["enable_merge_whitelist"].as_bool() != Some(true) {
            return Ok(RepoResult::new(repo, RepoStatus::Unchanged, None));
        }
        let mut allowed: Vec<String> = rule["merge_whitelist_usernames"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|u| u.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        if allowed.iter().any(|u| u.eq_ignore_ascii_case(login)) {
            return Ok(RepoResult::new(repo, RepoStatus::Unchanged, Some("merge")));
        }
        allowed.push(login.to_owned());
        let name_of_rule = rule_name(rule);
        self.send(
            Method::PATCH,
            &["repos", owner, name, "branch_protections", &name_of_rule],
            &json!({ "merge_whitelist_usernames": allowed }),
        )
        .await?;
        Ok(RepoResult::new(repo, RepoStatus::Done, Some("merge")))
    }
}

/// Scopes of the short-lived admin token Gitoodo creates with the user's own password on
/// Forgejo/Gitea (scope names since Forgejo/Gitea 1.20): creating the account and setting its
/// password (`write:admin`), collaborators and branch protection (`write:repository`), reading
/// users (`write:user`).
pub const TEMPORARY_TOKEN_SCOPES: [&str; 3] = ["write:admin", "write:repository", "write:user"];

/// Why the forge did not issue the temporary admin token for the user's password.
#[derive(Debug)]
pub enum ElevationError {
    /// The account uses two-factor authentication: ask for a one-time code.
    OtpRequired,
    /// The one-time code was wrong or expired.
    OtpInvalid,
    /// Login or password wrong (or no local password, e.g. sign-in through another provider).
    WrongPassword,
    /// The forge allows no password sign-in on its API here (security key enrolled, basic auth
    /// switched off): a pasted admin token is the way.
    PasswordBlocked,
    /// Any other forge failure, free of the password.
    Forge(ForgeError),
}

impl std::fmt::Display for ElevationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OtpRequired => f.write_str("the forge asks for a one-time code"),
            Self::OtpInvalid => f.write_str("the one-time code was not accepted"),
            Self::WrongPassword => f.write_str("login or password was not accepted"),
            Self::PasswordBlocked => f.write_str("the forge allows no password sign-in here"),
            Self::Forge(err) => write!(f, "{err}"),
        }
    }
}

/// The user's own Forgejo/Gitea sign-in, held only for issuing and deleting one temporary token.
/// Password and one-time code are [`Secret`]s: never printed and overwritten when dropped.
pub struct PasswordSignIn {
    base_url: String,
    login: String,
    password: Secret,
    otp: Option<Secret>,
}

/// A temporary admin token: the value for the setup and the id to delete it with.
pub struct TemporaryToken {
    pub token: Secret,
    pub id: u64,
    pub name: String,
}

/// The result of work done with a temporary token.
pub struct Elevated<T> {
    pub value: T,
    /// Name of the temporary token when it could not be deleted (the user deletes it by hand).
    pub left: Option<String>,
}

impl PasswordSignIn {
    #[must_use]
    pub fn new(base_url: &str, login: &str, password: Secret, otp: Option<Secret>) -> Self {
        Self {
            base_url: base_url.to_owned(),
            login: login.to_owned(),
            password,
            otp: otp.filter(|o| !o.expose().trim().is_empty()),
        }
    }

    fn client(&self) -> Result<HttpClient, ForgeError> {
        let basic = base64::engine::general_purpose::STANDARD.encode(format!(
            "{}:{}",
            self.login,
            self.password.expose()
        ));
        HttpClient::new(
            &self.base_url,
            "Authorization",
            Secret::new(format!("Basic {basic}")),
        )
    }

    /// Sends one request signed in with the password (and the one-time code, under both the
    /// Forgejo and the Gitea header name).
    async fn send(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<&Value>,
    ) -> Result<(StatusCode, super::http::Reply), ForgeError> {
        let http = self.client()?;
        let mut parts = vec!["api", "v1", "users", self.login.as_str()];
        parts.extend_from_slice(segments);
        let url = http.endpoint(&parts, &[]);
        let headers: Vec<(&'static str, &Secret)> = match &self.otp {
            Some(otp) => vec![("X-Forgejo-OTP", otp), ("X-Gitea-OTP", otp)],
            None => Vec::new(),
        };
        http.send_unchecked(method, url, body, &headers).await
    }

    /// A refusal in words without the password or the code.
    fn refusal(&self, status: StatusCode, reply: &super::http::Reply) -> ForgeError {
        let err = super::http::classify_status(status, &reply.headers, &reply.text())
            .unwrap_or_else(|| ForgeError::server(status.as_u16()));
        let err = scrub(&self.password, err);
        match &self.otp {
            Some(otp) => scrub(otp, err),
            None => err,
        }
    }

    /// Issues a temporary token with [`TEMPORARY_TOKEN_SCOPES`] for the own account.
    ///
    /// # Errors
    /// [`ElevationError`]: one-time code needed or wrong, password wrong or not allowed, or the
    /// forge's failure.
    pub async fn create_token(&self, name: &str) -> Result<TemporaryToken, ElevationError> {
        let body = json!({"name": name, "scopes": TEMPORARY_TOKEN_SCOPES});
        let (status, reply) = self
            .send(Method::POST, &["tokens"], Some(&body))
            .await
            .map_err(ElevationError::Forge)?;
        if status == StatusCode::UNAUTHORIZED {
            let said = reply.text().to_ascii_lowercase();
            return Err(
                if said.contains("security key")
                    || said.contains("webauthn")
                    || said.contains("basic auth")
                    || said.contains("basic authorization")
                {
                    ElevationError::PasswordBlocked
                } else if said.contains("otp")
                    || said.contains("two-factor")
                    || said.contains("2fa")
                {
                    if self.otp.is_some() {
                        ElevationError::OtpInvalid
                    } else {
                        ElevationError::OtpRequired
                    }
                } else {
                    ElevationError::WrongPassword
                },
            );
        }
        if !status.is_success() {
            return Err(ElevationError::Forge(self.refusal(status, &reply)));
        }
        let value: Value = reply.json().map_err(ElevationError::Forge)?;
        let token = token_of(&value, "sha1").map_err(ElevationError::Forge)?;
        let id = value["id"]
            .as_u64()
            .ok_or_else(|| ElevationError::Forge(ForgeError::Decode("token without id".into())))?;
        Ok(TemporaryToken {
            token,
            id,
            name: name.to_owned(),
        })
    }

    /// Deletes the temporary token again (a missing one counts as deleted).
    ///
    /// # Errors
    /// The forge error, e.g. a one-time code that expired meanwhile.
    pub async fn delete_token(&self, token: &TemporaryToken) -> Result<(), ForgeError> {
        let id = token.id.to_string();
        let (status, reply) = self.send(Method::DELETE, &["tokens", &id], None).await?;
        if status.is_success() || status == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(self.refusal(status, &reply))
        }
    }

    /// Issues a temporary admin token named `name`, runs `work` with it and deletes the token
    /// afterwards, whatever `work` returned. A failed deletion is reported in
    /// [`Elevated::left`], never as an error, so the work's own result is not lost.
    ///
    /// # Errors
    /// [`ElevationError`] when the token cannot be issued; `work` has not run then.
    pub async fn with_temporary_token<T, F, Fut>(
        &self,
        name: &str,
        work: F,
    ) -> Result<Elevated<T>, ElevationError>
    where
        F: FnOnce(Secret) -> Fut,
        Fut: Future<Output = T>,
    {
        let temporary = self.create_token(name).await?;
        let value = work(temporary.token.clone()).await;
        let left = match self.delete_token(&temporary).await {
            Ok(()) => None,
            Err(err) => {
                tracing::warn!(
                    event = "temporary_admin_token_left",
                    error = err.category(),
                    "the temporary admin token could not be deleted"
                );
                Some(temporary.name.clone())
            }
        };
        Ok(Elevated { value, left })
    }
}

/// Accepts the open GitHub invitations of the worker (`worker_token`) to any of `repos`, so the
/// user need not sign in as the worker. Returns the repositories accepted now.
///
/// # Errors
/// The forge error; fine-grained tokens cannot read invitations (403), the user then accepts by
/// hand.
pub async fn accept_invitations(
    base_url: &str,
    worker_token: &str,
    repos: &[String],
) -> Result<Vec<String>, ForgeError> {
    let worker = Provisioner::new(ForgeKind::GitHub, base_url, worker_token)?;
    let open = worker.get(&["user", "repository_invitations"], &[]).await?;
    let mut accepted = Vec::new();
    for invitation in open.as_array().map(Vec::as_slice).unwrap_or_default() {
        let Some(full_name) = invitation["repository"]["full_name"].as_str() else {
            continue;
        };
        let Some(id) = invitation["id"].as_u64() else {
            continue;
        };
        if !repos.iter().any(|r| r.eq_ignore_ascii_case(full_name)) {
            continue;
        }
        worker
            .http
            .send(
                Method::PATCH,
                worker.url(&["user", "repository_invitations", &id.to_string()], &[]),
                None,
            )
            .await?;
        accepted.push(full_name.to_owned());
    }
    Ok(accepted)
}

fn token_of(reply: &Value, key: &str) -> Result<Secret, ForgeError> {
    reply[key]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(Secret::new)
        .ok_or_else(|| ForgeError::Decode("token answer without a token".into()))
}

/// A forge reason with the password blanked out (a forge might echo the request).
fn scrub(password: &Secret, err: ForgeError) -> ForgeError {
    match err {
        ForgeError::Rejected { status, message } => ForgeError::Rejected {
            status,
            message: password.scrub(&message),
        },
        ForgeError::Server { status, message } => ForgeError::Server {
            status,
            message: password.scrub(&message),
        },
        other => other,
    }
}

fn login_taken() -> ForgeError {
    ForgeError::Rejected {
        status: 409,
        message: "the login belongs to an account Gitoodo did not create".into(),
    }
}

fn no_account_api() -> ForgeError {
    ForgeError::Rejected {
        status: 501,
        message: "this forge has no API to create accounts".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins_follow_the_forge_rules() {
        for ok in ["alice-gitoodo", "a", "gitoodo_worker.2", "A1"] {
            assert!(valid_login(ok), "{ok}");
        }
        for bad in [
            "",
            "-alice",
            "alice-",
            "al--ice",
            "al ice",
            "alice@x",
            "bot.git",
            "ümlaut",
            &"a".repeat(40),
        ] {
            assert!(!valid_login(bad), "{bad}");
        }
    }

    #[test]
    fn the_default_login_is_gitoodo_worker() {
        assert_eq!(DEFAULT_LOGIN, "gitoodo-worker");
        assert!(valid_login(DEFAULT_LOGIN));
    }

    #[test]
    fn the_default_email_is_a_plus_address_never_an_invented_domain() {
        assert_eq!(
            default_email(Some("me@example.org")).as_deref(),
            Some("me+gitoodo@example.org")
        );
        assert_eq!(
            default_email(Some("me+old@example.org")).as_deref(),
            Some("me+gitoodo@example.org")
        );
        assert_eq!(default_email(Some("1+me@users.noreply.github.com")), None);
        assert_eq!(default_email(Some("not-an-address")), None);
        assert_eq!(default_email(None), None);
    }

    #[test]
    fn emails_are_checked_plainly() {
        assert!(valid_email("a+b@c.de"));
        for bad in [
            "", "a@b", "@c.de", "a@.de", "a@c.de.", "a b@c.de", "a@b@c.de",
        ] {
            assert!(!valid_email(bad), "{bad}");
        }
    }

    #[test]
    fn passwords_are_long_random_and_never_printed() {
        let a = random_password().unwrap();
        let b = random_password().unwrap();
        assert_ne!(a.expose(), b.expose());
        assert_eq!(a.expose().len(), 44);
        assert_eq!(format!("{a:?}"), "Secret(<redacted>)");
    }

    #[test]
    fn worker_tokens_get_the_worker_rights_only() {
        let gitea = worker_token_scopes(ForgeKind::Gitea);
        assert!(!gitea.iter().any(|s| s.contains("admin")));
        for need in super::super::rights::worker_rights(ForgeKind::Gitea) {
            assert!(need.scopes.iter().any(|s| gitea.contains(s)), "{need:?}");
        }
        assert_eq!(worker_token_scopes(ForgeKind::GitLab), ["api"]);
        assert!(worker_token_scopes(ForgeKind::GitHub).is_empty());
    }
}
