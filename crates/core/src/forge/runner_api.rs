//! Self-hosted CI runners at the forge (`crate::ci_runner`): the token a new runner registers
//! with, the runners a scope lists, and unregistering one. One endpoint family per forge:
//!
//! | Forge          | Registration                                                   | List / remove                                   |
//! |----------------|----------------------------------------------------------------|-------------------------------------------------|
//! | Forgejo, Gitea | `GET /api/v1/{repos/{o}/{r}\|orgs/{o}\|user}/actions/runners/registration-token` | `GET`/`DELETE …/actions/runners[/{id}]` |
//! | GitHub         | `POST /repos/{o}/{r}/actions/runners/registration-token` (or `/orgs/{o}/…`) | `GET`/`DELETE …/actions/runners[/{id}]` |
//! | GitLab         | `POST /api/v4/user/runners` (creates the runner, returns its own token) | `GET /api/v4/{projects\|groups}/{id}/runners`, `DELETE /api/v4/runners/{id}` |
//!
//! Rights: Forgejo/Gitea repository admin (`write:repository`; an organisation also
//! `write:organization`), GitHub "Administration: write" on the repository or "Self-hosted
//! runners: write" on the organisation (classic: `repo` / `admin:org`), GitLab `create_runner`
//! and `manage_runner` with the Maintainer or Owner role. GitHub has no runners of a personal
//! account: there a runner belongs to one repository.
//!
//! The registration token comes back as a [`RunnerToken`], which never prints and is wiped on
//! drop; the account token stays inside [`HttpClient`].

use super::ForgeError;
use super::http::{HttpClient, Secret};
use crate::model::ForgeKind;
use reqwest::Method;
use serde::Serialize;
use serde_json::{Value, json};

/// Where a runner registers: one repository, or its owner (organisation, group, or the token's
/// own account on Forgejo/Gitea), so every repository of that owner may use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RunnerScope {
    /// `owner/name` (GitLab: the project's full path).
    Repo { full_name: String },
    /// The owner of the repository: organisation, group (GitLab: its full path) or user.
    Owner { owner: String },
}

impl RunnerScope {
    /// The scope as people read it: `owner/name` or `owner`.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Repo { full_name } => full_name,
            Self::Owner { owner } => owner,
        }
    }

    /// The owner part: the whole name of an owner scope, everything before the last `/` of a
    /// repository.
    #[must_use]
    pub fn owner(&self) -> &str {
        match self {
            Self::Repo { full_name } => full_name.rsplit_once('/').map_or("", |(o, _)| o),
            Self::Owner { owner } => owner,
        }
    }
}

/// A registration token: never printed, wiped when dropped.
pub struct RunnerToken(Secret);

impl RunnerToken {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(Secret::new(value))
    }

    /// The token, only to hand it to the machine's standard input.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose()
    }
}

impl std::fmt::Debug for RunnerToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunnerToken(<redacted>)")
    }
}

/// What the forge hands out for a new runner.
#[derive(Debug)]
pub struct Registration {
    /// Forgejo/Gitea/GitHub: the registration token the runner program exchanges for its own
    /// credentials. GitLab: the runner's own authentication token (`glrt-…`).
    pub token: RunnerToken,
    /// GitLab creates the runner with the request: its id. `None` elsewhere (the runner gets its
    /// id when the program registers).
    pub runner_id: Option<u64>,
}

/// One runner a scope lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedRunner {
    pub id: u64,
    pub name: String,
    /// Connected (idle or busy), not offline.
    pub online: bool,
    pub labels: Vec<String>,
}

/// Settings of a GitLab runner created by [`RunnerApi::register`]; ignored elsewhere (the runner
/// program sends its labels itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitlabRunnerSettings {
    /// Shown in the runner list.
    pub description: String,
    pub tags: Vec<String>,
    /// Also takes jobs without tags (the Gitoodo gate job has none).
    pub run_untagged: bool,
}

/// Talks to one forge account about its runners.
pub struct RunnerApi {
    http: HttpClient,
    kind: ForgeKind,
}

pub(super) async fn detect_forgejo(http: &HttpClient) -> Result<bool, ForgeError> {
    let url = http.endpoint(&["api", "forgejo", "v1", "version"], &[]);
    match http.send(Method::GET, url, None).await {
        Ok(_) => Ok(true),
        Err(ForgeError::NotFound) => Ok(false),
        Err(err) => Err(err),
    }
}

impl RunnerApi {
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

    fn url(&self, segments: &[&str], query: &[(&str, String)]) -> url::Url {
        let mut all: Vec<&str> = match self.kind {
            ForgeKind::Gitea => vec!["api", "v1"],
            ForgeKind::GitHub => Vec::new(),
            ForgeKind::GitLab => vec!["api", "v4"],
        };
        all.extend_from_slice(segments);
        self.http.endpoint(&all, query)
    }

    /// Whether a Gitea-API server is Forgejo (it answers its own version endpoint). Always
    /// `false` for GitHub and GitLab.
    ///
    /// # Errors
    /// The server cannot be asked.
    pub async fn is_forgejo(&self) -> Result<bool, ForgeError> {
        if self.kind != ForgeKind::Gitea {
            return Ok(false);
        }
        detect_forgejo(&self.http).await
    }

    /// The login of the token's account.
    async fn login(&self) -> Result<String, ForgeError> {
        let v: Value = self
            .http
            .send(Method::GET, self.url(&["user"], &[]), None)
            .await?
            .json()?;
        v["login"]
            .as_str()
            .or_else(|| v["username"].as_str())
            .map(str::to_owned)
            .ok_or_else(|| ForgeError::Decode("user without login".to_owned()))
    }

    /// Path segments of the scope's runner collection (`…/actions/runners`), Forgejo/Gitea and
    /// GitHub. A Forgejo/Gitea owner that is the token's own account is `user`.
    async fn runners_path(&self, scope: &RunnerScope) -> Result<Vec<String>, ForgeError> {
        let mut parts: Vec<String> = match scope {
            RunnerScope::Repo { full_name } => {
                let (owner, name) = full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                vec!["repos".into(), owner.into(), name.into()]
            }
            RunnerScope::Owner { owner } => {
                if self.kind == ForgeKind::Gitea && self.login().await?.eq_ignore_ascii_case(owner)
                {
                    vec!["user".into()]
                } else if self.kind == ForgeKind::GitHub
                    && self.login().await?.eq_ignore_ascii_case(owner)
                {
                    return Err(ForgeError::Rejected {
                        status: 422,
                        message: "GitHub has no runners of a personal account; register the runner for a repository".into(),
                    });
                } else {
                    vec!["orgs".into(), owner.clone()]
                }
            }
        };
        parts.extend(["actions".into(), "runners".into()]);
        Ok(parts)
    }

    /// The numeric id of a GitLab project or group.
    async fn gitlab_id(&self, scope: &RunnerScope) -> Result<(String, u64), ForgeError> {
        let (kind, path) = match scope {
            RunnerScope::Repo { full_name } => ("projects", full_name.as_str()),
            RunnerScope::Owner { owner } => ("groups", owner.as_str()),
        };
        let v: Value = self
            .http
            .send(Method::GET, self.url(&[kind, path], &[]), None)
            .await?
            .json()?;
        let id = v["id"]
            .as_u64()
            .ok_or_else(|| ForgeError::Decode(format!("{kind} without id")))?;
        Ok((kind.to_owned(), id))
    }

    /// A registration for a new runner of `scope`. On GitLab this creates the runner (with
    /// `gitlab`'s tags) and returns its own token and id.
    ///
    /// # Errors
    /// The forge refused (missing right: `Forbidden`) or cannot be reached.
    pub async fn register(
        &self,
        scope: &RunnerScope,
        gitlab: &GitlabRunnerSettings,
    ) -> Result<Registration, ForgeError> {
        match self.kind {
            ForgeKind::Gitea | ForgeKind::GitHub => {
                let mut parts = self.runners_path(scope).await?;
                parts.push("registration-token".into());
                let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                // Forgejo/Gitea hand it out with GET (POST works on newer versions only),
                // GitHub only with POST.
                let method = if self.kind == ForgeKind::Gitea {
                    Method::GET
                } else {
                    Method::POST
                };
                let v: Value = self
                    .http
                    .send(method, self.url(&parts, &[]), None)
                    .await?
                    .json()?;
                let token = v["token"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| ForgeError::Decode("no registration token".into()))?;
                Ok(Registration {
                    token: RunnerToken::new(token),
                    runner_id: None,
                })
            }
            ForgeKind::GitLab => {
                let (kind, id) = self.gitlab_id(scope).await?;
                let body = gitlab_create_body(&kind, id, gitlab);
                let v: Value = self
                    .http
                    .send(
                        Method::POST,
                        self.url(&["user", "runners"], &[]),
                        Some(&body),
                    )
                    .await?
                    .json()?;
                let token = v["token"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| ForgeError::Decode("no runner token".into()))?;
                Ok(Registration {
                    token: RunnerToken::new(token),
                    runner_id: v["id"].as_u64(),
                })
            }
        }
    }

    /// The runners registered for `scope` (first page of 100; enough to find one by name).
    ///
    /// # Errors
    /// The forge refused or cannot be reached.
    pub async fn list(&self, scope: &RunnerScope) -> Result<Vec<ListedRunner>, ForgeError> {
        let (url, gitlab) = match self.kind {
            ForgeKind::Gitea | ForgeKind::GitHub => {
                let parts = self.runners_path(scope).await?;
                let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                let query = if self.kind == ForgeKind::Gitea {
                    vec![("limit", "50".to_owned())]
                } else {
                    vec![("per_page", "100".to_owned())]
                };
                (self.url(&parts, &query), false)
            }
            ForgeKind::GitLab => {
                let (kind, id) = self.gitlab_id(scope).await?;
                let id = id.to_string();
                (
                    self.url(&[&kind, &id, "runners"], &[("per_page", "100".to_owned())]),
                    true,
                )
            }
        };
        let v: Value = self.http.send(Method::GET, url, None).await?.json()?;
        Ok(if gitlab {
            gitlab_listed(&v)
        } else {
            listed(&v)
        })
    }

    /// Unregisters runner `id` of `scope`. A runner the forge no longer knows counts as removed.
    ///
    /// # Errors
    /// The forge refused (missing right) or cannot be reached.
    pub async fn unregister(&self, scope: &RunnerScope, id: u64) -> Result<(), ForgeError> {
        let id = id.to_string();
        let url = match self.kind {
            ForgeKind::Gitea | ForgeKind::GitHub => {
                let mut parts = self.runners_path(scope).await?;
                parts.push(id);
                let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                self.url(&parts, &[])
            }
            ForgeKind::GitLab => self.url(&["runners", &id], &[]),
        };
        match self.http.send(Method::DELETE, url, None).await {
            Ok(_) | Err(ForgeError::NotFound) => Ok(()),
            Err(err) => Err(err),
        }
    }
}

/// The body of GitLab's `POST /user/runners` for a project's or group's runner (pure).
fn gitlab_create_body(kind: &str, id: u64, gitlab: &GitlabRunnerSettings) -> Value {
    let mut body = json!({
        "description": gitlab.description,
        "tag_list": gitlab.tags.join(","),
        "run_untagged": gitlab.run_untagged,
    });
    if kind == "projects" {
        body["runner_type"] = json!("project_type");
        body["project_id"] = json!(id);
        // A project runner stays with this project.
        body["locked"] = json!(true);
    } else {
        body["runner_type"] = json!("group_type");
        body["group_id"] = json!(id);
    }
    body
}

/// Runners of a Forgejo list (plain array), a Gitea or GitHub list (`{"runners": [...]}`), with
/// labels as names or objects (pure).
fn listed(v: &Value) -> Vec<ListedRunner> {
    let all = v.as_array().or_else(|| v["runners"].as_array());
    all.into_iter()
        .flatten()
        .filter_map(|r| {
            Some(ListedRunner {
                id: r["id"].as_u64()?,
                name: r["name"].as_str().unwrap_or_default().to_owned(),
                online: match r["status"].as_str() {
                    Some(s) => s != "offline",
                    None => r["online"].as_bool().unwrap_or(true),
                },
                labels: r["labels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.as_str().or_else(|| l["name"].as_str()))
                    .map(str::to_owned)
                    .collect(),
            })
        })
        .collect()
}

/// Runners of a GitLab list (pure). The name is the description; tags are not part of the list.
fn gitlab_listed(v: &Value) -> Vec<ListedRunner> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(ListedRunner {
                id: r["id"].as_u64()?,
                name: r["description"]
                    .as_str()
                    .or_else(|| r["name"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
                online: r["status"].as_str() == Some("online"),
                labels: Vec::new(),
            })
        })
        .collect()
}

/// The web address of a forge account's base (GitHub's runner registers with the web URL, not
/// the API's): `https://api.github.com` is `https://github.com`, an Enterprise `…/api/v3` its
/// host (pure).
#[must_use]
pub fn web_root(kind: ForgeKind, base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if kind != ForgeKind::GitHub {
        return trimmed.to_owned();
    }
    match url::Url::parse(trimmed) {
        Ok(u) if u.host_str() == Some("api.github.com") => "https://github.com".to_owned(),
        _ => trimmed
            .strip_suffix("/api/v3")
            .unwrap_or(trimmed)
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_partial_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn gitlab_settings() -> GitlabRunnerSettings {
        GitlabRunnerSettings {
            description: "gitoodo-ubu".into(),
            tags: vec!["gitoodo-gate".into(), "linux-x64".into()],
            run_untagged: true,
        }
    }

    fn repo() -> RunnerScope {
        RunnerScope::Repo {
            full_name: "acme/app".into(),
        }
    }

    #[test]
    fn scopes_name_their_owner() {
        assert_eq!(repo().owner(), "acme");
        assert_eq!(repo().name(), "acme/app");
        let group = RunnerScope::Repo {
            full_name: "grp/sub/app".into(),
        };
        assert_eq!(group.owner(), "grp/sub");
        let owner = RunnerScope::Owner {
            owner: "acme".into(),
        };
        assert_eq!(owner.owner(), "acme");
        assert_eq!(
            serde_json::to_value(&owner).unwrap(),
            json!({"kind": "owner", "owner": "acme"})
        );
    }

    #[test]
    fn the_token_never_prints() {
        let token = RunnerToken::new("s3cr3t");
        assert!(!format!("{token:?}").contains("s3cr3t"));
        let reg = Registration {
            token,
            runner_id: None,
        };
        assert!(!format!("{reg:?}").contains("s3cr3t"));
    }

    #[test]
    fn github_registers_with_its_web_address() {
        assert_eq!(
            web_root(ForgeKind::GitHub, "https://api.github.com/"),
            "https://github.com"
        );
        assert_eq!(
            web_root(ForgeKind::GitHub, "https://ghe.corp/api/v3"),
            "https://ghe.corp"
        );
        assert_eq!(
            web_root(ForgeKind::Gitea, "http://nas:3300/"),
            "http://nas:3300"
        );
    }

    #[test]
    fn lists_of_every_forge_are_read() {
        let forgejo =
            json!([{"id": 7, "name": "gitoodo-ubu", "status": "idle", "labels": ["gitoodo-gate"]}]);
        assert_eq!(
            listed(&forgejo),
            vec![ListedRunner {
                id: 7,
                name: "gitoodo-ubu".into(),
                online: true,
                labels: vec!["gitoodo-gate".into()],
            }]
        );
        let github = json!({"total_count": 1, "runners": [{"id": 9, "name": "gitoodo-ubu",
            "status": "offline", "labels": [{"id": 1, "name": "self-hosted"}]}]});
        assert_eq!(listed(&github)[0].labels, vec!["self-hosted".to_owned()]);
        assert!(!listed(&github)[0].online);
        let gitlab = json!([{"id": 3, "description": "gitoodo-ubu", "status": "online"}]);
        assert_eq!(gitlab_listed(&gitlab)[0].name, "gitoodo-ubu");
        assert!(gitlab_listed(&gitlab)[0].online);
    }

    #[test]
    fn a_gitlab_runner_is_created_for_its_project_or_group() {
        let body = gitlab_create_body("projects", 42, &gitlab_settings());
        assert_eq!(
            body,
            json!({"runner_type": "project_type", "project_id": 42, "locked": true,
                "description": "gitoodo-ubu", "tag_list": "gitoodo-gate,linux-x64", "run_untagged": true})
        );
        let body = gitlab_create_body("groups", 5, &gitlab_settings());
        assert_eq!(body["runner_type"], json!("group_type"));
        assert_eq!(body["group_id"], json!(5));
        assert!(body.get("locked").is_none());
    }

    #[tokio::test]
    async fn forgejo_hands_out_a_token_for_a_repo_an_org_and_the_own_account() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/acme/app/actions/runners/registration-token",
            ))
            .and(header("Authorization", "token pat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"token": "reg-1"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/user"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "me"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/user/actions/runners/registration-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"token": "reg-2"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/orgs/acme/actions/runners/registration-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"token": "reg-3"})))
            .mount(&server)
            .await;
        let api = RunnerApi::new(ForgeKind::Gitea, &server.uri(), "pat").unwrap();
        let gl = gitlab_settings();
        let reg = api.register(&repo(), &gl).await.unwrap();
        assert_eq!((reg.token.expose(), reg.runner_id), ("reg-1", None));
        let own = RunnerScope::Owner { owner: "Me".into() };
        assert_eq!(
            api.register(&own, &gl).await.unwrap().token.expose(),
            "reg-2"
        );
        let org = RunnerScope::Owner {
            owner: "acme".into(),
        };
        assert_eq!(
            api.register(&org, &gl).await.unwrap().token.expose(),
            "reg-3"
        );
    }

    #[tokio::test]
    async fn forgejo_is_told_from_gitea_and_runners_are_listed_and_removed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/forgejo/v1/version"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version": "17.0.1"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/acme/app/actions/runners"))
            .and(query_param("limit", "50"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!([{"id": 4, "name": "gitoodo-ubu", "status": "idle", "labels": []}]),
            ))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v1/repos/acme/app/actions/runners/4"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v1/repos/acme/app/actions/runners/5"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let api = RunnerApi::new(ForgeKind::Gitea, &server.uri(), "pat").unwrap();
        assert!(api.is_forgejo().await.unwrap());
        assert_eq!(api.list(&repo()).await.unwrap()[0].id, 4);
        api.unregister(&repo(), 4).await.unwrap();
        // Gone already: nothing left to do.
        api.unregister(&repo(), 5).await.unwrap();

        let gitea = MockServer::start().await;
        let api = RunnerApi::new(ForgeKind::Gitea, &gitea.uri(), "pat").unwrap();
        assert!(!api.is_forgejo().await.unwrap());
    }

    #[tokio::test]
    async fn github_posts_for_a_token_and_refuses_a_personal_account() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(
                "/api/v3/repos/acme/app/actions/runners/registration-token",
            ))
            .and(header("Authorization", "Bearer pat"))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(
                    json!({"token": "gh-reg", "expires_at": "2026-12-04T10:00:00Z"}),
                ),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v3/orgs/acme/actions/runners/registration-token"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({"token": "gh-org"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v3/user"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"login": "me"})))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v3/repos/acme/app/actions/runners/12"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let api = RunnerApi::new(ForgeKind::GitHub, &server.uri(), "pat").unwrap();
        let gl = gitlab_settings();
        assert_eq!(
            api.register(&repo(), &gl).await.unwrap().token.expose(),
            "gh-reg"
        );
        let org = RunnerScope::Owner {
            owner: "acme".into(),
        };
        assert_eq!(
            api.register(&org, &gl).await.unwrap().token.expose(),
            "gh-org"
        );
        let me = RunnerScope::Owner { owner: "me".into() };
        let err = api.register(&me, &gl).await.unwrap_err();
        assert!(err.to_string().contains("personal account"), "{err}");
        api.unregister(&repo(), 12).await.unwrap();
    }

    #[tokio::test]
    async fn gitlab_creates_the_runner_and_deletes_it_by_id() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v4/projects/acme%2Fapp"))
            .and(header("PRIVATE-TOKEN", "pat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 42})))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/v4/user/runners"))
            .and(body_partial_json(
                json!({"runner_type": "project_type", "project_id": 42,
                "tag_list": "gitoodo-gate,linux-x64", "run_untagged": true}),
            ))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(
                    json!({"id": 77, "token": "glrt-abc", "token_expires_at": null}),
                ),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v4/projects/42/runners"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!([{"id": 77, "description": "gitoodo-ubu", "status": "online"}]),
            ))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/v4/runners/77"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let api = RunnerApi::new(ForgeKind::GitLab, &server.uri(), "pat").unwrap();
        let reg = api.register(&repo(), &gitlab_settings()).await.unwrap();
        assert_eq!((reg.token.expose(), reg.runner_id), ("glrt-abc", Some(77)));
        assert_eq!(api.list(&repo()).await.unwrap()[0].name, "gitoodo-ubu");
        api.unregister(&repo(), 77).await.unwrap();
    }

    #[tokio::test]
    async fn a_missing_right_is_named() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/acme/app/actions/runners/registration-token",
            ))
            .respond_with(ResponseTemplate::new(403).set_body_json(
                json!({"message": "token does not have at least one of required scope(s): [write:repository]"}),
            ))
            .mount(&server)
            .await;
        let api = RunnerApi::new(ForgeKind::Gitea, &server.uri(), "pat").unwrap();
        let err = api.register(&repo(), &gitlab_settings()).await.unwrap_err();
        assert!(matches!(err, ForgeError::Forbidden { .. }), "{err:?}");
    }
}
