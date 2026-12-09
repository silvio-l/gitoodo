//! GitLab adapter (REST v4 at `<base>/api/v4`, `PRIVATE-TOKEN: <PAT>`).
//!
//! Issues and merge requests live on separate endpoints and have separate `iid` counters; the
//! adapter merges both into [`Issue`] lists. Methods addressing one item take an [`IssueKind`]
//! and go straight to the matching endpoint.

use async_trait::async_trait;
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use time::OffsetDateTime;

use super::ForgeAdapter;
use super::check_logs::{self, JobLog};
use super::error::ForgeError;
use super::http::{HttpClient, PAGE_LIMIT, Page, RetryPolicy, Secret, collect_pages};
use super::pulls::{
    closing_refs, failed_check, gitlab_deleted as deleted_account, gitlab_mergeable,
    gitlab_pipeline, is_fork,
};
use super::url::web_url;
use crate::model::{
    CheckResult, ChecksState, Comment, FailedCheck, Issue, IssueEdit, IssueKind, IssueQuery,
    LabelCount, MergeMethod, MergeOptions, NewIssue, NewPull, PullState, PullStatus, Repo,
    RequiredChecks, User,
};
use crate::orchestration::trust::Permission;

/// Path segment of the issue and merge-request endpoints.
const KINDS: [(IssueKind, &str); 2] = [
    (IssueKind::Issue, "issues"),
    (IssueKind::Pull, "merge_requests"),
];

const fn endpoint_of(kind: IssueKind) -> &'static str {
    match kind {
        IssueKind::Issue => "issues",
        IssueKind::Pull => "merge_requests",
    }
}

#[derive(Debug, Clone)]
pub struct GitLabAdapter {
    http: HttpClient,
}

impl GitLabAdapter {
    fn releases(&self) -> super::release::ReleaseApi<'_> {
        super::release::ReleaseApi {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
    }

    /// Every issue of `repo` matching `extra`, with its milestone.
    async fn managed_with(
        &self,
        repo: &Repo,
        extra: &[(&'static str, String)],
    ) -> Result<Vec<super::maintenance::ManagedIssue>, ForgeError> {
        let api = super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        };
        api.list_with(repo, "issues", extra)
            .await?
            .into_iter()
            .filter(|raw| raw["pull_request"].is_null())
            .map(|raw| {
                let dto: IssueDto = serde_json::from_value(raw.clone())
                    .map_err(|_| ForgeError::Decode("invalid issue payload".into()))?;
                super::maintenance::managed(
                    issue_from(repo, IssueKind::Issue, dto),
                    &raw,
                    crate::model::ForgeKind::GitLab,
                )
            })
            .collect()
    }

    /// `base_url` is the server origin as entered by the user (sub-path installs allowed).
    ///
    /// # Errors
    /// `InvalidBaseUrl` or `Unauthorized` (token not sendable as a header).
    pub fn new(base_url: &str, token: &str) -> Result<Self, ForgeError> {
        Ok(Self {
            http: HttpClient::new(base_url, "PRIVATE-TOKEN", Secret::new(token))?,
        })
    }

    /// Repeat transient failures according to `retry` (see [`RetryPolicy`]).
    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.http = self.http.with_retry(retry);
        self
    }

    /// GitLab addresses assignees by numeric id; resolve each username.
    async fn user_ids(&self, usernames: &[String]) -> Result<Vec<u64>, ForgeError> {
        let mut ids = Vec::with_capacity(usernames.len());
        for username in usernames {
            let found: Vec<IdDto> = self
                .get(&["users"], &[("username", username.clone())])
                .await?;
            let Some(user) = found.first() else {
                return Err(ForgeError::Rejected {
                    status: 422,
                    message: format!("user '{username}' does not exist"),
                });
            };
            ids.push(user.id);
        }
        Ok(ids)
    }

    /// `PUT` on one issue/MR with the given fields.
    async fn put_item(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        payload: &serde_json::Value,
    ) -> Result<(), ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let url = self.url(&["projects", &id, endpoint_of(kind), &num], &[]);
        self.http.send(Method::PUT, url, Some(payload)).await?;
        Ok(())
    }

    fn url(&self, segments: &[&str], query: &[(&str, String)]) -> url::Url {
        let mut all = vec!["api", "v4"];
        all.extend_from_slice(segments);
        self.http.endpoint(&all, query)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<T, ForgeError> {
        self.http.get_json(self.url(segments, query)).await
    }

    async fn pages<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<Vec<T>, ForgeError> {
        Ok(self.pages_dated(segments, query).await?.0)
    }

    /// [`Self::pages`] plus the forge's time (`Date`) of the first page's reply.
    async fn pages_dated<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<(Vec<T>, Option<time::OffsetDateTime>), ForgeError> {
        let date = std::sync::Mutex::new(None);
        let items = collect_pages(|page| {
            let date = &date;
            async move {
                let mut q = query.to_vec();
                q.push(("page", page.to_string()));
                q.push(("per_page", PAGE_LIMIT.to_string()));
                let reply = self
                    .http
                    .send(Method::GET, self.url(segments, &q), None)
                    .await?;
                if page == 1 {
                    *date
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        super::open_items::reply_date(&reply.headers);
                }
                // `X-Next-Page` is present but empty on the last page.
                let has_next = reply
                    .headers
                    .get("x-next-page")
                    .map(|v| v.to_str().map(|s| !s.trim().is_empty()).unwrap_or_default());
                Ok(Page {
                    has_next: has_next.or_else(|| reply.link_has_next()),
                    items: reply.json::<Vec<T>>()?,
                })
            }
        })
        .await?;
        Ok((
            items,
            date.into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        ))
    }

    /// GitLab usernames of the authors of `commits` (merge request commits carry only a name and
    /// an email). An email resolves through GitLab's no-reply address (`<id>-<user>@users.noreply.…`),
    /// then through the user search (public email, or any email for an administrator token); an
    /// email that stays unknown falls back to the accounts whose display name equals the commit's
    /// author name. Every match is kept, so a doubtful author is excluded rather than admitted.
    async fn commit_author_logins(
        &self,
        commits: &[serde_json::Value],
    ) -> Result<Vec<String>, ForgeError> {
        let mut seen = std::collections::BTreeSet::new();
        let mut logins: Vec<String> = Vec::new();
        let add = |logins: &mut Vec<String>, login: &str| {
            if !login.is_empty() && !logins.iter().any(|l| l.eq_ignore_ascii_case(login)) {
                logins.push(login.to_owned());
            }
        };
        for c in commits {
            let email = c["author_email"].as_str().unwrap_or_default().trim();
            let name = c["author_name"].as_str().unwrap_or_default().trim();
            if !seen.insert((email.to_ascii_lowercase(), name.to_owned())) {
                continue;
            }
            if let Some(login) = noreply_login(email) {
                add(&mut logins, login);
                continue;
            }
            let mut found = false;
            if email.contains('@') {
                let users: Vec<serde_json::Value> = self
                    .get(&["users"], &[("search", email.to_owned())])
                    .await?;
                for u in &users {
                    let matches = ["public_email", "email", "commit_email"].iter().any(|k| {
                        u[*k]
                            .as_str()
                            .is_some_and(|e| e.eq_ignore_ascii_case(email))
                    });
                    if let Some(login) = u["username"].as_str().filter(|_| matches) {
                        add(&mut logins, login);
                        found = true;
                    }
                }
            }
            if !found && !name.is_empty() {
                let users: Vec<serde_json::Value> =
                    self.get(&["users"], &[("search", name.to_owned())]).await?;
                for u in &users {
                    if u["name"].as_str().is_some_and(|n| n.trim() == name)
                        && let Some(login) = u["username"].as_str()
                    {
                        add(&mut logins, login);
                    }
                }
            }
        }
        Ok(logins)
    }

    /// Issues or merge requests of one project (one kind).
    async fn list_kind(
        &self,
        repo: &Repo,
        kind: IssueKind,
        endpoint: &str,
        query: &IssueQuery,
    ) -> Result<Vec<Issue>, ForgeError> {
        let id = repo.forge_id.to_string();
        let mut q = vec![("state", "opened".to_owned())];
        if !query.labels.is_empty() {
            q.push(("labels", query.labels.join(",")));
        }
        let dtos: Vec<IssueDto> = self.pages(&["projects", &id, endpoint], &q).await?;
        Ok(dtos
            .into_iter()
            .map(|d| issue_from(repo, kind, d))
            .collect())
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

#[derive(Deserialize)]
struct UserDto {
    username: String,
    name: Option<String>,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct IdDto {
    id: u64,
}

#[derive(Deserialize)]
struct IidDto {
    iid: u64,
}

#[derive(Deserialize)]
struct NameDto {
    username: String,
    /// "Ghost User" for the placeholder of deleted accounts ([`deleted_account`]).
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct ProjectDto {
    id: u64,
    path_with_namespace: String,
    web_url: String,
    /// Only present for members who may see it.
    #[serde(default)]
    statistics: Option<ProjectStatisticsDto>,
}

#[derive(Deserialize)]
struct ProjectStatisticsDto {
    /// Bytes.
    #[serde(default)]
    repository_size: Option<u64>,
}

#[derive(Deserialize)]
struct IssueDto {
    iid: u64,
    title: String,
    description: Option<String>,
    labels: Option<Vec<String>>,
    assignees: Option<Vec<NameDto>>,
    author: Option<NameDto>,
    user_notes_count: Option<u32>,
    state: String,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    closed_at: Option<OffsetDateTime>,
    /// Only on merge requests.
    #[serde(default, with = "time::serde::rfc3339::option")]
    merged_at: Option<OffsetDateTime>,
    web_url: String,
}

#[derive(Deserialize)]
struct MergeRequestDto {
    iid: u64,
    title: String,
    description: Option<String>,
    #[serde(default)]
    labels: Option<Vec<String>>,
    web_url: String,
    detailed_merge_status: Option<String>,
    merge_status: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    updated_at: Option<OffsetDateTime>,
    /// Only on the single-MR payload.
    head_pipeline: Option<PipelineDto>,
    /// Commits the target gained since the branch forked; only on the single-MR payload.
    diverged_commits_count: Option<u64>,
    /// Head commit of the source branch.
    sha: Option<String>,
    /// The branch the merge request merges from.
    #[serde(default)]
    source_branch: String,
    /// The branch the merge request merges into.
    #[serde(default)]
    target_branch: String,
    author: Option<NameDto>,
    /// `draft` since GitLab 13.2, `work_in_progress` before (#2376).
    #[serde(default)]
    draft: Option<bool>,
    #[serde(default)]
    work_in_progress: Option<bool>,
    /// The projects the branch lives in and merges into; they differ for a fork.
    #[serde(default)]
    source_project_id: Option<u64>,
    #[serde(default)]
    target_project_id: Option<u64>,
    /// Only with `include_rebase_in_progress=true`.
    #[serde(default)]
    rebase_in_progress: Option<bool>,
    #[serde(default)]
    has_conflicts: Option<bool>,
}

#[derive(Deserialize)]
struct ProjectMergeDto {
    squash_option: Option<String>,
    /// `merge`, `rebase_merge` (semi-linear) or `ff` (fast-forward only).
    #[serde(default)]
    merge_method: Option<String>,
    /// "Pipelines must succeed".
    #[serde(default)]
    only_allow_merge_if_pipeline_succeeds: Option<bool>,
}

/// The merge call cannot choose the history style: the project's `merge_method` decides it. A
/// fast-forward merge is the plain merge call in an `ff` project (see `merge_options`).
fn squash_flag(method: MergeMethod) -> Result<bool, ForgeError> {
    match method {
        MergeMethod::Merge | MergeMethod::FastForward => Ok(false),
        MergeMethod::Squash => Ok(true),
        MergeMethod::Rebase => Err(ForgeError::Rejected {
            status: 405,
            message: "GitLab has no rebase merge via the API".to_owned(),
        }),
    }
}

#[derive(Deserialize)]
struct PipelineDto {
    status: String,
    /// Commit the pipeline ran for; a pipeline of an older head does not count for the new one.
    #[serde(default)]
    sha: Option<String>,
    /// The pipeline page; its failed jobs are one click away there.
    #[serde(default)]
    web_url: Option<String>,
}

/// One failed job of a pipeline (#1568).
#[derive(Deserialize)]
struct PipelineJobDto {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    allow_failure: bool,
}

/// GitLab gates on the head pipeline as a whole: a failed one is the one failed check.
fn failed_pipeline(pipeline: Option<&PipelineDto>, repo_url: &str) -> Vec<FailedCheck> {
    pipeline
        .filter(|p| gitlab_pipeline(Some(p.status.as_str())) == ChecksState::Failure)
        .map(|p| failed_check("pipeline", None, p.web_url.as_deref(), repo_url))
        .into_iter()
        .collect()
}

#[derive(Deserialize)]
struct NoteDto {
    id: u64,
    author: Option<NameDto>,
    body: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(default)]
    system: bool,
}

/// One linked issue of `GET /projects/:id/issues/:iid/links`.
#[derive(Deserialize)]
struct LinkDto {
    iid: u64,
    /// The link's own id, which the removal names.
    #[serde(default)]
    issue_link_id: u64,
    #[serde(default)]
    link_type: String,
    #[serde(default)]
    references: Option<LinkRefsDto>,
    #[serde(default)]
    web_url: Option<String>,
}

#[derive(Deserialize)]
struct LinkRefsDto {
    full: Option<String>,
}

/// The project path of a linked issue: from `references.full` (`group/project#12`), else from
/// its web address (`…/group/project/-/issues/12` after the host), else `repo`'s own.
fn link_repo(link: &LinkDto, repo: &Repo) -> String {
    let from_ref = link
        .references
        .as_ref()
        .and_then(|r| r.full.as_deref())
        .and_then(|full| full.rsplit_once('#'))
        .map(|(path, _)| path.to_owned())
        .filter(|path| path.contains('/'));
    let from_url = || {
        let url = url::Url::parse(link.web_url.as_deref()?).ok()?;
        let (path, _) = url.path().split_once("/-/")?;
        Some(path.trim_matches('/').to_owned()).filter(|p| p.contains('/'))
    };
    from_ref
        .or_else(from_url)
        .unwrap_or_else(|| repo.full_name.clone())
}

#[derive(Deserialize)]
struct PatSelfDto {
    scopes: Vec<String>,
}

impl From<UserDto> for User {
    fn from(u: UserDto) -> Self {
        Self {
            login: u.username,
            display_name: non_empty(u.name),
            avatar_url: non_empty(u.avatar_url),
        }
    }
}

impl From<ProjectDto> for Repo {
    fn from(p: ProjectDto) -> Self {
        let owner = p
            .path_with_namespace
            .rsplit_once('/')
            .map(|(group, _)| group.to_owned())
            .unwrap_or_default();
        Self {
            full_name: p.path_with_namespace,
            owner,
            size_kb: p
                .statistics
                .and_then(|s| s.repository_size)
                .map(|bytes| bytes.div_ceil(1024)),
            forge_id: p.id,
            html_url: p.web_url,
        }
    }
}

/// A closed issue or merge request of a list payload, with its closing time and whether it was
/// merged.
fn closed_from(repo: &Repo, kind: IssueKind, d: IssueDto) -> crate::model::ClosedIssue {
    let merged = kind == IssueKind::Pull && (d.state == "merged" || d.merged_at.is_some());
    let closed_at = d.closed_at.or(d.merged_at);
    crate::model::ClosedIssue {
        issue: issue_from(repo, kind, d),
        closed_at,
        merged,
        // The API records no close reason.
        reason: None,
    }
}

fn issue_from(repo: &Repo, kind: IssueKind, d: IssueDto) -> Issue {
    Issue {
        repo: repo.full_name.clone(),
        number: d.iid,
        kind,
        title: d.title,
        body: d.description.unwrap_or_default(),
        labels: d.labels.unwrap_or_default(),
        assignees: d
            .assignees
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.username)
            .collect(),
        author: d.author.map(|a| a.username).unwrap_or_default(),
        // The list payload does not say who commented last; the sync layer derives it
        // from `list_comments` when it needs it.
        last_commenter: None,
        comments: d.user_notes_count.unwrap_or(0),
        open: d.state == "opened",
        updated_at: d.updated_at,
        html_url: d.web_url,
    }
}

fn comment_from(repo: &Repo, endpoint: &str, number: u64, d: NoteDto) -> Comment {
    Comment {
        id: d.id,
        author: d.author.map(|a| a.username).unwrap_or_default(),
        body: d.body.unwrap_or_default(),
        created_at: d.created_at,
        html_url: format!("{}/-/{endpoint}/{number}#note_{}", repo.html_url, d.id),
    }
}

/// Scopes of `scopes` the app still needs: `read_api` or `api` for reading, `api` for answering.
fn missing_from(scopes: &[String]) -> Vec<String> {
    let has = |name: &str| scopes.iter().any(|s| s == name);
    if has("api") {
        Vec::new()
    } else if has("read_api") {
        vec!["api".to_owned()]
    } else {
        vec!["read_api".to_owned(), "api".to_owned()]
    }
}

#[async_trait]
impl ForgeAdapter for GitLabAdapter {
    async fn recent_threads(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::loops::ThreadHead>, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .recent_threads(repo, since)
        .await
    }

    async fn closed_issue_times(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::IssueTimes>, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .closed_issue_times(repo, since)
        .await
    }

    async fn managed_issues(
        &self,
        repo: &Repo,
    ) -> Result<Vec<super::maintenance::ManagedIssue>, ForgeError> {
        self.managed_with(repo, &[]).await
    }

    async fn milestone_issues(
        &self,
        repo: &Repo,
        milestone: &super::maintenance::Milestone,
    ) -> Result<Vec<super::maintenance::ManagedIssue>, ForgeError> {
        let filter = super::release::milestone_filter(crate::model::ForgeKind::GitLab, milestone);
        self.managed_with(repo, &[filter]).await
    }

    async fn create_milestone_with(
        &self,
        repo: &Repo,
        spec: &super::release::MilestoneSpec,
    ) -> Result<super::maintenance::Milestone, ForgeError> {
        self.releases().create_milestone(repo, spec).await
    }

    async fn edit_milestone(
        &self,
        repo: &Repo,
        milestone: &super::maintenance::Milestone,
        edit: &super::release::MilestoneEdit,
    ) -> Result<super::maintenance::Milestone, ForgeError> {
        self.releases().edit_milestone(repo, milestone, edit).await
    }

    async fn tag(
        &self,
        repo: &Repo,
        name: &str,
    ) -> Result<Option<super::release::TagRef>, ForgeError> {
        self.releases().tag(repo, name).await
    }

    async fn tag_names(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        self.releases().tag_names(repo).await
    }

    async fn create_tag(
        &self,
        repo: &Repo,
        new: &super::release::NewTag,
    ) -> Result<super::release::TagRef, ForgeError> {
        self.releases().create_tag(repo, new).await
    }

    async fn tag_date(&self, repo: &Repo, name: &str) -> Result<Option<String>, ForgeError> {
        self.releases().tag_date(repo, name).await
    }

    async fn delete_milestone(
        &self,
        repo: &Repo,
        milestone: &super::maintenance::Milestone,
    ) -> Result<(), ForgeError> {
        self.releases().delete_milestone(repo, milestone).await
    }

    async fn delete_tag(&self, repo: &Repo, name: &str) -> Result<(), ForgeError> {
        self.releases().delete_tag(repo, name).await
    }

    async fn commits_ahead(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<u64>, ForgeError> {
        self.releases().commits_ahead(repo, base, head).await
    }

    async fn changed_files(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<Vec<String>>, ForgeError> {
        self.releases().changed_files(repo, base, head).await
    }

    async fn move_tag(
        &self,
        repo: &Repo,
        new: &super::release::NewTag,
    ) -> Result<super::release::TagRef, ForgeError> {
        self.releases().move_tag(repo, new).await
    }

    async fn release_by_tag(
        &self,
        repo: &Repo,
        tag: &str,
    ) -> Result<Option<super::release::ForgeRelease>, ForgeError> {
        self.releases().release_by_tag(repo, tag).await
    }

    async fn create_release(
        &self,
        repo: &Repo,
        new: &super::release::NewRelease,
    ) -> Result<super::release::ForgeRelease, ForgeError> {
        self.releases().create_release(repo, new).await
    }

    async fn edit_release(
        &self,
        repo: &Repo,
        release: &super::release::ForgeRelease,
        edit: &super::release::ReleaseEdit,
    ) -> Result<super::release::ForgeRelease, ForgeError> {
        self.releases().edit_release(repo, release, edit).await
    }

    async fn merged_pulls(
        &self,
        repo: &Repo,
        milestone: &super::maintenance::Milestone,
    ) -> Result<Vec<super::release::ReleasePull>, ForgeError> {
        self.releases().merged_pulls(repo, milestone).await
    }

    async fn branch_head(&self, repo: &Repo, branch: &str) -> Result<Option<String>, ForgeError> {
        self.releases().branch_head(repo, branch).await
    }

    async fn file_at(
        &self,
        repo: &Repo,
        path: &str,
        git_ref: &str,
    ) -> Result<Option<super::release::RepoFile>, ForgeError> {
        self.releases().file(repo, path, git_ref).await
    }

    async fn root_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
    ) -> Result<Vec<super::release::RepoEntry>, ForgeError> {
        self.releases().root_entries(repo, git_ref).await
    }

    async fn context_root_entries(
        &self,
        repo: &Repo,
        commit: &str,
    ) -> Result<Vec<super::release::RepoEntry>, ForgeError> {
        self.releases().context_root_entries(repo, commit).await
    }

    async fn directory_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
        path: &str,
    ) -> Result<Vec<super::release::RepoEntry>, ForgeError> {
        self.releases().directory_entries(repo, git_ref, path).await
    }

    async fn commit_file(
        &self,
        repo: &Repo,
        commit: &super::release::FileCommit,
    ) -> Result<(), ForgeError> {
        self.releases().commit_file(repo, commit).await
    }

    async fn commit_files(
        &self,
        repo: &Repo,
        commit: &super::release::FilesCommit,
    ) -> Result<(), ForgeError> {
        self.releases().commit_files(repo, commit).await
    }

    async fn milestones(
        &self,
        repo: &Repo,
    ) -> Result<Vec<super::maintenance::Milestone>, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .milestones(repo)
        .await
    }

    async fn repo_labels(
        &self,
        repo: &Repo,
    ) -> Result<Vec<super::maintenance::RepoLabel>, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .labels(repo)
        .await
    }

    async fn candidates(
        &self,
        repo: Option<&Repo>,
        catalog: super::candidates::Catalog,
        query: &str,
    ) -> Result<super::candidates::Candidates, ForgeError> {
        super::candidates::Lister {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .list(repo, catalog, query)
        .await
    }

    async fn list_branches(
        &self,
        repo: &Repo,
        prefix: &str,
    ) -> Result<Vec<super::branches::RemoteBranch>, ForgeError> {
        self.branches().list(repo, prefix).await
    }

    async fn open_pull_heads(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        self.branches().open_heads(repo).await
    }

    async fn search_items(
        &self,
        repo: &Repo,
        word: &str,
    ) -> Result<Vec<super::search::FoundItem>, ForgeError> {
        super::search::Search {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .items(repo, word)
        .await
    }

    async fn fixing_pulls(
        &self,
        repo: &Repo,
        issue: u64,
        mentioned: &[u64],
    ) -> Result<Vec<super::branches::FixPull>, ForgeError> {
        self.branches().fixing_pulls(repo, issue, mentioned).await
    }

    async fn branch_pulls(
        &self,
        repo: &Repo,
    ) -> Result<Vec<super::branches::BranchPull>, ForgeError> {
        self.branches().branch_pulls(repo).await
    }

    async fn delete_remote_branch(&self, repo: &Repo, branch: &str) -> Result<(), ForgeError> {
        self.branches().delete(repo, branch).await
    }

    async fn repo_current_name(&self, full_name: &str) -> Result<Option<String>, ForgeError> {
        super::settings::RepoAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .current_name(full_name)
        .await
    }

    async fn repo_settings(
        &self,
        repo: &Repo,
    ) -> Result<super::settings::RepoSettings, ForgeError> {
        super::settings::RepoAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .settings(repo)
        .await
    }

    async fn branch_rules(
        &self,
        repo: &Repo,
        branch: &str,
    ) -> Result<super::settings::BranchRules, ForgeError> {
        super::settings::RepoAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .rules(repo, branch)
        .await
    }

    async fn create_repo(&self, new: &super::setup::NewRepo) -> Result<Repo, ForgeError> {
        super::setup::RepoSetup {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .create(new)
        .await
    }

    async fn repo_file_exists(
        &self,
        repo: &Repo,
        path: &str,
        branch: &str,
    ) -> Result<bool, ForgeError> {
        super::setup::RepoSetup {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .file_exists(repo, path, branch)
        .await
    }

    async fn put_repo_file(
        &self,
        repo: &Repo,
        path: &str,
        branch: &str,
        content: &str,
        message: &str,
    ) -> Result<(), ForgeError> {
        super::setup::RepoSetup {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .put_file(repo, path, branch, content, message)
        .await
    }

    async fn apply_setting(
        &self,
        repo: &Repo,
        fix: &super::settings::SettingFix,
    ) -> Result<(), ForgeError> {
        super::settings::RepoAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .apply(repo, fix)
        .await
    }

    async fn put_repo_label(
        &self,
        repo: &Repo,
        existing: Option<&super::maintenance::RepoLabel>,
        label: &super::maintenance::LabelSpec,
    ) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .put_label(repo, existing, label)
        .await
    }

    async fn label_usage(&self, repo: &Repo, label: &str) -> Result<u64, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .label_usage(repo, label)
        .await
    }

    async fn delete_repo_label(
        &self,
        repo: &Repo,
        label: &super::maintenance::RepoLabel,
    ) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .delete_label(repo, label)
        .await
    }

    async fn close_milestone(&self, repo: &Repo, id: u64) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .close_milestone(repo, id)
        .await
    }

    async fn create_milestone(&self, repo: &Repo, title: &str) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .create_milestone(repo, title)
        .await
    }

    async fn set_milestone(
        &self,
        repo: &Repo,
        number: u64,
        milestone: Option<u64>,
    ) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
        .set_milestone(repo, number, milestone)
        .await
    }

    async fn label_adder(
        &self,
        repo: &Repo,
        number: u64,
        labels: &[String],
    ) -> Result<Option<String>, ForgeError> {
        let (project, iid) = (repo.forge_id.to_string(), number.to_string());
        let events: Vec<serde_json::Value> = self
            .pages(
                &[
                    "projects",
                    &project,
                    "merge_requests",
                    &iid,
                    "resource_label_events",
                ],
                &[],
            )
            .await?;
        Ok(super::pulls::label_adder(&events, labels))
    }

    async fn commit_date(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Option<time::OffsetDateTime>, ForgeError> {
        let project = repo.forge_id.to_string();
        let commit: serde_json::Value = self
            .get(&["projects", &project, "repository", "commits", sha], &[])
            .await?;
        Ok(super::pulls::commit_date(&commit))
    }

    async fn pull_opened(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<time::OffsetDateTime>, ForgeError> {
        let (project, iid) = (repo.forge_id.to_string(), number.to_string());
        let pull: serde_json::Value = self
            .get(&["projects", &project, "merge_requests", &iid], &[])
            .await?;
        Ok(super::pulls::opened(&pull))
    }

    async fn user_permission(&self, repo: &Repo, login: &str) -> Result<Permission, ForgeError> {
        let users: Vec<IdDto> = self
            .get(&["users"], &[("username", login.to_owned())])
            .await?;
        let Some(user) = users.first() else {
            return Ok(Permission::Unknown);
        };
        let (project, user) = (repo.forge_id.to_string(), user.id.to_string());
        // `members/all` includes access inherited from groups; a non-member answers 404.
        match self
            .get::<MemberDto>(&["projects", &project, "members", "all", &user], &[])
            .await
        {
            Ok(member) => Ok(Permission::from_gitlab_level(member.access_level)),
            Err(ForgeError::NotFound) => Ok(Permission::Read),
            Err(other) => Err(other),
        }
    }

    async fn current_user(&self) -> Result<User, ForgeError> {
        Ok(self.get::<UserDto>(&["user"], &[]).await?.into())
    }

    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        match self
            .get::<PatSelfDto>(&["personal_access_tokens", "self"], &[])
            .await
        {
            Ok(pat) => Ok(missing_from(&pat.scopes)),
            // Older GitLab (before 15.5) or a non-PAT token: probe reading instead. Writing
            // (`api`) cannot be probed without posting, so it is not reported then.
            Err(ForgeError::NotFound) => {
                let query = [("per_page", "1".to_owned())];
                match self
                    .http
                    .send(Method::GET, self.url(&["todos"], &query), None)
                    .await
                {
                    Ok(_) => Ok(Vec::new()),
                    Err(ForgeError::Forbidden { .. }) => {
                        Ok(vec!["read_api".to_owned(), "api".to_owned()])
                    }
                    Err(other) => Err(other),
                }
            }
            Err(other) => Err(other),
        }
    }

    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        let query = [("membership", "true".to_owned())];
        let dtos: Vec<ProjectDto> = self.pages(&["projects"], &query).await?;
        Ok(dtos.into_iter().map(Repo::from).collect())
    }

    async fn list_issues(&self, repo: &Repo, query: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        let mut all = Vec::new();
        for (kind, endpoint) in KINDS {
            if query.kind.is_none_or(|k| k == kind) {
                all.extend(self.list_kind(repo, kind, endpoint, query).await?);
            }
        }
        // Filtered client-side: the MR endpoint lacks `assignee_username` on older versions.
        if let Some(assignee) = &query.assignee {
            all.retain(|i| i.assignees.iter().any(|x| x.eq_ignore_ascii_case(assignee)));
        }
        Ok(all)
    }

    async fn open_items(&self, repo: &Repo) -> Result<Vec<Issue>, ForgeError> {
        let id = repo.forge_id.to_string();
        let key = format!("{} {}", self.http.auth_id(), repo.html_url);
        // Issues and merge requests are two listings; the earlier of their two times counts.
        let listed = |query: Vec<(&'static str, String)>| {
            let id = &id;
            async move {
                let mut out = super::open_items::Listed {
                    items: Vec::new(),
                    date: None,
                };
                for (kind, endpoint) in KINDS {
                    let (dtos, date) = self
                        .pages_dated::<IssueDto>(&["projects", id, endpoint], &query)
                        .await?;
                    out.items
                        .extend(dtos.into_iter().map(|d| issue_from(repo, kind, d)));
                    out.date = match (out.date, date) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                }
                Ok(out)
            }
        };
        super::open_items::read(
            &key,
            || listed(vec![("state", "opened".to_owned())]),
            // Without `state` both endpoints list every state.
            |since| listed(vec![("updated_after", since)]),
        )
        .await
    }

    async fn closed_page(
        &self,
        repo: &Repo,
        page: u32,
    ) -> Result<crate::model::IssuePage, ForgeError> {
        let id = repo.forge_id.to_string();
        let mut page_out = crate::model::IssuePage {
            items: Vec::new(),
            more: false,
            total: Some(0),
        };
        // Issues and merge requests are separate lists: the same page of each, merged.
        for (kind, endpoint) in KINDS {
            let query = [
                ("state", "closed".to_owned()),
                ("order_by", "updated_at".to_owned()),
                ("sort", "desc".to_owned()),
                ("page", page.max(1).to_string()),
                ("per_page", PAGE_LIMIT.to_string()),
            ];
            let reply = match self
                .http
                .send(
                    Method::GET,
                    self.url(&["projects", &id, endpoint], &query),
                    None,
                )
                .await
            {
                Ok(reply) => reply,
                // Merge requests or issues switched off for the project: the other list still shows.
                Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => continue,
                Err(err) => return Err(err),
            };
            let next = reply
                .headers
                .get("x-next-page")
                .map(|v| v.to_str().map(|s| !s.trim().is_empty()).unwrap_or_default());
            let next = next.or_else(|| reply.link_has_next());
            // GitLab leaves `X-Total` out for very large lists; then the sum stays open.
            let total = reply.header_u64("x-total");
            page_out.total = page_out.total.zip(total).map(|(a, b)| a + b);
            let dtos = reply.json::<Vec<IssueDto>>()?;
            page_out.more |= next.unwrap_or(dtos.len() >= PAGE_LIMIT);
            page_out
                .items
                .extend(dtos.into_iter().map(|d| closed_from(repo, kind, d)));
        }
        page_out
            .items
            .sort_by_key(|i| std::cmp::Reverse(i.issue.updated_at));
        Ok(page_out)
    }

    async fn get_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Issue, ForgeError> {
        let id = repo.forge_id.to_string();
        let number = number.to_string();
        let dto: IssueDto = self
            .get(&["projects", &id, endpoint_of(kind), &number], &[])
            .await?;
        Ok(issue_from(repo, kind, dto))
    }

    async fn list_comments(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let endpoint = endpoint_of(kind);
        let query = [
            ("order_by", "created_at".to_owned()),
            ("sort", "asc".to_owned()),
        ];
        let notes: Vec<NoteDto> = self
            .pages(&["projects", &id, endpoint, &num, "notes"], &query)
            .await?;
        Ok(notes
            .into_iter()
            .filter(|n| !n.system)
            .map(|n| comment_from(repo, endpoint, number, n))
            .collect())
    }

    async fn issue_blockers(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<(String, u64)>, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        // Only "is blocked by" links block; "relates to" and "blocks" do not. A tier without
        // linked issues answers 404 or 403.
        match self
            .pages::<LinkDto>(&["projects", &id, "issues", &num, "links"], &[])
            .await
        {
            Ok(links) => Ok(links
                .into_iter()
                .filter(|l| l.link_type == "is_blocked_by")
                .map(|l| (link_repo(&l, repo), l.iid))
                .collect()),
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    async fn remove_issue_blocker(
        &self,
        repo: &Repo,
        number: u64,
        blocker: &(String, u64),
    ) -> Result<(), ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let links: Vec<LinkDto> = self
            .pages(&["projects", &id, "issues", &num, "links"], &[])
            .await?;
        for link in links.iter().filter(|l| {
            l.link_type == "is_blocked_by" && l.iid == blocker.1 && link_repo(l, repo) == blocker.0
        }) {
            let link_id = link.issue_link_id.to_string();
            self.http
                .send(
                    Method::DELETE,
                    self.url(&["projects", &id, "issues", &num, "links", &link_id], &[]),
                    None,
                )
                .await?;
        }
        Ok(())
    }

    async fn post_comment(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        body: &str,
    ) -> Result<Comment, ForgeError> {
        super::once::comment(self, self.http.auth_id(), repo, number, kind, body, async {
            let id = repo.forge_id.to_string();
            let num = number.to_string();
            let endpoint = endpoint_of(kind);
            let payload = serde_json::json!({ "body": body });
            let url = self.url(&["projects", &id, endpoint, &num, "notes"], &[]);
            let reply = self.http.send(Method::POST, url, Some(&payload)).await?;
            Ok(comment_from(
                repo,
                endpoint,
                number,
                reply.json::<NoteDto>()?,
            ))
        })
        .await
    }

    async fn edit_comment(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        id: u64,
        body: &str,
    ) -> Result<(), ForgeError> {
        let project = repo.forge_id.to_string();
        let (num, note) = (number.to_string(), id.to_string());
        let url = self.url(
            &[
                "projects",
                &project,
                endpoint_of(kind),
                &num,
                "notes",
                &note,
            ],
            &[],
        );
        let payload = serde_json::json!({ "body": body });
        self.http.send(Method::PUT, url, Some(&payload)).await?;
        Ok(())
    }

    async fn close_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<(), ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let url = self.url(&["projects", &id, endpoint_of(kind), &num], &[]);
        let payload = serde_json::json!({ "state_event": "close" });
        self.http.send(Method::PUT, url, Some(&payload)).await?;
        Ok(())
    }

    async fn reopen_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<(), ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let url = self.url(&["projects", &id, endpoint_of(kind), &num], &[]);
        let payload = serde_json::json!({ "state_event": "reopen" });
        self.http.send(Method::PUT, url, Some(&payload)).await?;
        Ok(())
    }

    async fn add_labels(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        if labels.is_empty() {
            return Ok(());
        }
        let payload = serde_json::json!({ "add_labels": labels.join(",") });
        self.put_item(repo, number, kind, &payload).await
    }

    async fn remove_label(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        label: &str,
    ) -> Result<(), ForgeError> {
        let payload = serde_json::json!({ "remove_labels": label });
        self.put_item(repo, number, kind, &payload).await
    }

    async fn set_assignees(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        assignees: &[String],
    ) -> Result<(), ForgeError> {
        let ids = self.user_ids(assignees).await?;
        // An empty `assignee_ids` list unassigns everybody.
        let payload = serde_json::json!({ "assignee_ids": ids });
        self.put_item(repo, number, kind, &payload).await
    }

    async fn create_issue(&self, repo: &Repo, new: &NewIssue) -> Result<Issue, ForgeError> {
        super::once::issue(self, self.http.auth_id(), repo, new, async {
            let id = repo.forge_id.to_string();
            let ids = self.user_ids(&new.assignees).await?;
            let payload = serde_json::json!({
                "title": new.title,
                "description": new.body,
                "labels": new.labels.join(","),
                "assignee_ids": ids,
            });
            let url = self.url(&["projects", &id, "issues"], &[]);
            let reply = self.http.send(Method::POST, url, Some(&payload)).await?;
            Ok(issue_from(
                repo,
                IssueKind::Issue,
                reply.json::<IssueDto>()?,
            ))
        })
        .await
    }

    fn attachment_support(&self) -> super::attachments::AttachmentSupport {
        super::attachments::AttachmentSupport::BeforeIssue
    }

    async fn upload_attachment(
        &self,
        repo: &Repo,
        _number: Option<u64>,
        file: &super::http::MultipartFile<'_>,
    ) -> Result<super::attachments::Attached, ForgeError> {
        let id = repo.forge_id.to_string();
        let url = self.url(&["projects", &id, "uploads"], &[]);
        let reply = self.http.send_multipart(url, "file", file).await?;
        let dto: super::attachments::GitLabUploadDto = reply.json()?;
        Ok(super::attachments::Attached {
            name: dto.alt.unwrap_or_else(|| file.name.to_owned()),
            link: dto.url,
        })
    }

    async fn issue_attachments(
        &self,
        _repo: &Repo,
        _number: u64,
        body: &str,
    ) -> Result<Vec<super::attachments::Attached>, ForgeError> {
        Ok(super::attachments::gitlab_upload_links(body)
            .into_iter()
            .map(|(secret, name)| super::attachments::Attached {
                name: super::attachments::decoded_name(&name),
                link: format!("/uploads/{secret}/{name}"),
            })
            .collect())
    }

    async fn download_attachment(
        &self,
        repo: &Repo,
        file: &super::attachments::Attached,
        max: usize,
    ) -> Result<Vec<u8>, ForgeError> {
        let Some((secret, name)) = super::attachments::gitlab_upload_links(&file.link)
            .into_iter()
            .next()
        else {
            return Err(ForgeError::InvalidBaseUrl);
        };
        let id = repo.forge_id.to_string();
        let name = super::attachments::decoded_name(&name);
        let url = self.url(&["projects", &id, "uploads", &secret, &name], &[]);
        self.http.download(url, max).await
    }

    async fn update_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        edit: &IssueEdit,
    ) -> Result<Issue, ForgeError> {
        let mut payload = serde_json::Map::new();
        if let Some(title) = &edit.title {
            payload.insert("title".into(), title.clone().into());
        }
        if let Some(body) = &edit.body {
            payload.insert("description".into(), body.clone().into());
        }
        if !payload.is_empty() {
            self.put_item(repo, number, kind, &serde_json::Value::Object(payload))
                .await?;
        }
        self.get_issue(repo, number, kind).await
    }

    async fn open_pull(&self, repo: &Repo, new: &NewPull) -> Result<Issue, ForgeError> {
        super::once::pull(self, self.http.auth_id(), repo, new, async {
            let id = repo.forge_id.to_string();
            let payload = serde_json::json!({
                "source_branch": new.head,
                "target_branch": new.base,
                "title": new.title,
                "description": new.body,
            });
            let url = self.url(&["projects", &id, "merge_requests"], &[]);
            let reply = self.http.send(Method::POST, url, Some(&payload)).await?;
            let created: IidDto = reply.json()?;
            self.get_issue(repo, created.iid, IssueKind::Pull).await
        })
        .await
    }

    async fn merge_pull(
        &self,
        repo: &Repo,
        number: u64,
        method: MergeMethod,
        head_sha: Option<&str>,
    ) -> Result<(), ForgeError> {
        let squash = squash_flag(method)?;
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let url = self.url(&["projects", &id, "merge_requests", &num, "merge"], &[]);
        let mut payload =
            serde_json::json!({ "squash": squash, "should_remove_source_branch": true });
        if let Some(sha) = head_sha {
            payload["sha"] = sha.into();
        }
        self.http.send(Method::PUT, url, Some(&payload)).await?;
        Ok(())
    }

    async fn pull_state(&self, repo: &Repo, number: u64) -> Result<PullState, ForgeError> {
        #[derive(Deserialize)]
        struct StateDto {
            state: String,
        }
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let d: StateDto = self
            .get(&["projects", &id, "merge_requests", &num], &[])
            .await?;
        Ok(match d.state.as_str() {
            "merged" => PullState::Merged,
            "opened" => PullState::Open,
            _ => PullState::Closed,
        })
    }

    async fn pull_head_sha(&self, repo: &Repo, number: u64) -> Result<String, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let d: MergeRequestDto = self
            .get(&["projects", &id, "merge_requests", &num], &[])
            .await?;
        d.sha.ok_or(ForgeError::NotFound)
    }

    async fn pull_files(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<super::pulls::PullFiles>, ForgeError> {
        #[derive(Deserialize)]
        struct CountDto {
            /// `"12"`, `"1000+"` when cut, `null` until GitLab computed the diff.
            #[serde(default)]
            changes_count: Option<String>,
        }
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let count: CountDto = self
            .get(&["projects", &id, "merge_requests", &num], &[])
            .await?;
        let Some(count) = count.changes_count else {
            return Ok(None);
        };
        let entries = self
            .pages(&["projects", &id, "merge_requests", &num, "diffs"], &[])
            .await?;
        let mut files = super::pulls::PullFiles::read(entries, count.parse().ok(), None);
        files.complete &= !count.ends_with('+');
        Ok(Some(files))
    }

    async fn pull_base_branch(&self, repo: &Repo, number: u64) -> Result<String, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let d: MergeRequestDto = self
            .get(&["projects", &id, "merge_requests", &num], &[])
            .await?;
        if d.target_branch.is_empty() {
            return Err(ForgeError::NotFound);
        }
        Ok(d.target_branch)
    }

    /// Rebase and fast-forward are project-wide GitLab settings, not choices of the merge call:
    /// an `ff` project merges by fast-forward, `merge` and `rebase_merge` (semi-linear) with a
    /// merge commit; squash is possible in all three unless the project forbids it. `ff` and
    /// semi-linear need the branch on top of the target, which GitLab can rebase itself.
    async fn merge_options(&self, repo: &Repo) -> Result<MergeOptions, ForgeError> {
        let id = repo.forge_id.to_string();
        let d: ProjectMergeDto = self.get(&["projects", &id], &[]).await?;
        let style = d.merge_method.as_deref().unwrap_or("merge");
        let mut methods = vec![if style == "ff" {
            MergeMethod::FastForward
        } else {
            MergeMethod::Merge
        }];
        if d.squash_option.as_deref() != Some("never") {
            methods.push(MergeMethod::Squash);
        }
        Ok(MergeOptions {
            methods,
            auto_merge: true,
            linear: matches!(style, "ff" | "rebase_merge"),
        })
    }

    async fn enable_auto_merge(
        &self,
        repo: &Repo,
        number: u64,
        method: MergeMethod,
    ) -> Result<(), ForgeError> {
        let squash = squash_flag(method)?;
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let url = self.url(&["projects", &id, "merge_requests", &num, "merge"], &[]);
        let payload = serde_json::json!({
            "squash": squash,
            "merge_when_pipeline_succeeds": true,
            "should_remove_source_branch": true,
        });
        self.http.send(Method::PUT, url, Some(&payload)).await?;
        Ok(())
    }

    /// `need_rebase` is only set in `ff` and semi-linear projects; the diverged count (asked for
    /// explicitly, GitLab omits it otherwise) covers the plain merge style.
    async fn is_up_to_date(&self, repo: &Repo, number: u64) -> Result<bool, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let d: MergeRequestDto = self
            .get(
                &["projects", &id, "merge_requests", &num],
                &[("include_diverged_commits_count", "true".to_owned())],
            )
            .await?;
        Ok(d.detailed_merge_status.as_deref() != Some("need_rebase")
            && d.diverged_commits_count.unwrap_or(0) == 0)
    }

    /// The failed pipeline is one check: its failed jobs (not those allowed to fail) each give
    /// a log, named after the job.
    async fn failed_job_logs(
        &self,
        repo: &Repo,
        checks: &[FailedCheck],
        max_jobs: usize,
        keep: usize,
    ) -> Result<Vec<JobLog>, ForgeError> {
        let project = repo.forge_id.to_string();
        let mut logs = Vec::new();
        for check in checks {
            let Some(pipeline) = check
                .url
                .as_deref()
                .and_then(|link| check_logs::gitlab_pipeline(link, &repo.full_name))
            else {
                continue;
            };
            let pipeline = pipeline.to_string();
            let jobs: Vec<PipelineJobDto> = match self
                .get(
                    &["projects", &project, "pipelines", &pipeline, "jobs"],
                    &[("scope[]", "failed".to_owned())],
                )
                .await
            {
                Ok(jobs) => jobs,
                Err(err) => {
                    tracing::debug!(category = err.category(), "check jobs unread");
                    continue;
                }
            };
            for job in jobs.into_iter().filter(|job| !job.allow_failure) {
                if logs.len() >= max_jobs {
                    return Ok(logs);
                }
                let url = self.url(
                    &["projects", &project, "jobs", &job.id.to_string(), "trace"],
                    &[],
                );
                match self.http.log_tail(url, keep).await {
                    Ok(raw) => logs.push(JobLog {
                        name: job.name,
                        raw,
                    }),
                    Err(err) => tracing::debug!(category = err.category(), "check log unread"),
                }
            }
        }
        Ok(logs)
    }

    async fn required_checks(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<RequiredChecks, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let d: MergeRequestDto = self
            .get(&["projects", &id, "merge_requests", &num], &[])
            .await?;
        // GitLab gates merging on the head pipeline as a whole. One of an older head (the new
        // pipeline is not created yet) is pending for this head.
        let head = d.sha.as_deref();
        let pipeline = d.head_pipeline.map(|p| {
            if p.sha.is_some() && p.sha.as_deref() != head {
                ChecksState::Pending
            } else {
                gitlab_pipeline(Some(p.status.as_str()))
            }
        });
        let reported: Vec<CheckResult> = pipeline
            .filter(|s| *s != ChecksState::None)
            .map(|state| CheckResult {
                name: "pipeline".to_owned(),
                state,
            })
            .into_iter()
            .collect();
        // "Pipelines must succeed": the pipeline is required, and pending until it exists. Without
        // the setting GitLab requires nothing; the merge gate then waits for what is reported.
        let must_pass = match self.get::<ProjectMergeDto>(&["projects", &id], &[]).await {
            Ok(p) => p.only_allow_merge_if_pipeline_succeeds.unwrap_or(false),
            Err(ForgeError::Forbidden { .. } | ForgeError::NotFound) => false,
            Err(err) => return Err(err),
        };
        let checks = if must_pass {
            vec![CheckResult {
                name: "pipeline".to_owned(),
                state: reported.first().map_or(ChecksState::Pending, |c| c.state),
            }]
        } else {
            Vec::new()
        };
        Ok(RequiredChecks {
            required_known: true,
            checks,
            reported,
        })
    }

    /// Asks GitLab to rebase the source branch onto the target (asynchronous). Nothing is sent
    /// while a rebase runs; a branch with conflicts is refused, since GitLab cannot rebase it.
    async fn rebase_pull(&self, repo: &Repo, number: u64) -> Result<(), ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let d: MergeRequestDto = self
            .get(
                &["projects", &id, "merge_requests", &num],
                &[("include_rebase_in_progress", "true".to_owned())],
            )
            .await?;
        if d.rebase_in_progress == Some(true) {
            return Ok(());
        }
        if d.has_conflicts == Some(true) || d.detailed_merge_status.as_deref() == Some("conflict") {
            return Err(ForgeError::Rejected {
                status: 409,
                message: "the branch conflicts with its target".to_owned(),
            });
        }
        let url = self.url(&["projects", &id, "merge_requests", &num, "rebase"], &[]);
        self.http.send(Method::PUT, url, None).await?;
        Ok(())
    }

    /// A new pipeline for the merge request (`POST …/merge_requests/:iid/pipelines`): GitLab runs
    /// it on the current head without closing anything.
    async fn rerun_checks(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<super::CheckRerun, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let url = self.url(&["projects", &id, "merge_requests", &num, "pipelines"], &[]);
        self.http.send(Method::POST, url, None).await?;
        Ok(super::CheckRerun::NewPipeline)
    }

    async fn review_feedback(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<super::review::ReviewItem>, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let discussions: Vec<serde_json::Value> = self
            .pages(
                &["projects", &id, "merge_requests", &num, "discussions"],
                &[],
            )
            .await?;
        // The reviewers' state exists from GitLab 17 on; older servers answer 404.
        let reviewers: Vec<serde_json::Value> = match self
            .get(&["projects", &id, "merge_requests", &num, "reviewers"], &[])
            .await
        {
            Ok(list) => list,
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Vec::new(),
            Err(err) => return Err(err),
        };
        let page = format!("{}/-/merge_requests/{number}", repo.html_url);
        Ok(super::review::from_gitlab(&discussions, &reviewers, &page))
    }

    async fn pull_facts(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<crate::approvals::PullFacts, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let mr: serde_json::Value = self
            .get(&["projects", &id, "merge_requests", &num], &[])
            .await?;
        let head_sha = mr["diff_refs"]["head_sha"]
            .as_str()
            .or_else(|| mr["sha"].as_str())
            .unwrap_or_default()
            .to_owned();
        let base_branch = mr["target_branch"].as_str().unwrap_or_default().to_owned();
        let mut authors = Vec::new();
        if let Some(u) = mr["author"]["username"].as_str()
            && !u.is_empty()
        {
            authors.push(u.to_owned());
        }
        // Commit authors count for `exclude_authors` too; an unreadable commit list or user
        // lookup stops the evaluation (the dispatcher holds) instead of leaving the rule open.
        let commits: Vec<serde_json::Value> = self
            .pages(&["projects", &id, "merge_requests", &num, "commits"], &[])
            .await?;
        for login in self.commit_author_logins(&commits).await? {
            if !authors.iter().any(|a| a.eq_ignore_ascii_case(&login)) {
                authors.push(login);
            }
        }
        let diffs: Vec<serde_json::Value> = self
            .pages(&["projects", &id, "merge_requests", &num, "diffs"], &[])
            .await?;
        let mut files = Vec::with_capacity(diffs.len());
        let mut patches = Vec::with_capacity(diffs.len());
        for d in &diffs {
            let path = d["new_path"]
                .as_str()
                .or_else(|| d["old_path"].as_str())
                .unwrap_or_default();
            if path.is_empty() {
                continue;
            }
            let old_path = d["old_path"]
                .as_str()
                .filter(|s| !s.is_empty() && *s != path)
                .map(str::to_owned);
            let patch = d["diff"].as_str().unwrap_or_default();
            let (added, removed) = super::review::diff_line_counts(patch);
            let status = if d["new_file"].as_bool() == Some(true) {
                "added"
            } else if d["deleted_file"].as_bool() == Some(true) {
                "removed"
            } else if d["renamed_file"].as_bool() == Some(true) {
                "renamed"
            } else {
                "modified"
            };
            files.push(crate::approvals::FileChange {
                path: path.to_owned(),
                old_path: old_path.clone(),
                added,
                removed,
            });
            patches.push(crate::approvals::PatchEntry {
                path: path.to_owned(),
                old_path,
                status: status.to_owned(),
                modes: d["a_mode"]
                    .as_str()
                    .zip(d["b_mode"].as_str())
                    .map(|(a, b)| (a.to_owned(), b.to_owned())),
                patch: Some(patch.to_owned()),
                blob_sha: None,
            });
        }
        let fingerprint = crate::approvals::fingerprint_patches(&patches, &head_sha);
        Ok(crate::approvals::PullFacts {
            head_sha,
            base_branch,
            authors,
            files,
            fingerprint,
        })
    }

    async fn pull_review_approvals(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<crate::approvals::ForgeApproval>, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let data: serde_json::Value = match self
            .get(&["projects", &id, "merge_requests", &num, "approvals"], &[])
            .await
        {
            Ok(v) => v,
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        Ok(data["approved_by"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let login = entry["user"]["username"].as_str()?.to_owned();
                let uid = entry["user"]["id"]
                    .as_u64()
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                Some(crate::approvals::ForgeApproval {
                    login,
                    commit_id: String::new(),
                    id: uid,
                })
            })
            .collect())
    }

    async fn team_members(&self, _repo: &Repo, team: &str) -> Result<Vec<String>, ForgeError> {
        let group = team.trim().trim_start_matches('@');
        if group.is_empty() {
            return Ok(Vec::new());
        }
        let members: Vec<serde_json::Value> =
            match self.pages(&["groups", group, "members", "all"], &[]).await {
                Ok(list) => list,
                Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => return Ok(Vec::new()),
                Err(err) => return Err(err),
            };
        Ok(members
            .iter()
            .filter_map(|u| u["username"].as_str().map(str::to_owned))
            .collect())
    }

    async fn set_commit_status(
        &self,
        repo: &Repo,
        sha: &str,
        status: &super::review::CommitStatus,
    ) -> Result<(), ForgeError> {
        use crate::pr_review::report::StatusState;
        let id = repo.forge_id.to_string();
        let url = self.url(&["projects", &id, "statuses", sha], &[]);
        let state = match status.state {
            StatusState::Pending => "running",
            StatusState::Success => "success",
            StatusState::Failure | StatusState::Error => "failed",
        };
        let mut payload = serde_json::json!({
            "state": state,
            "name": status.context,
            "description": status.description,
        });
        if !status.target_url.is_empty() {
            payload["target_url"] = serde_json::Value::String(status.target_url.clone());
        }
        match self.http.send(Method::POST, url, Some(&payload)).await {
            Ok(_) => Ok(()),
            // GitLab refuses to set a state the status already has ("Cannot transition status").
            Err(ForgeError::Rejected { message, .. })
                if message.to_ascii_lowercase().contains("cannot transition") =>
            {
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    /// One discussion per note at its line of the new file, placed with the merge request's
    /// diff versions; GitLab has no review body, the summary goes on the conversation.
    async fn post_line_review(
        &self,
        repo: &Repo,
        number: u64,
        sha: &str,
        _body: &str,
        notes: &[super::review::LineNote],
    ) -> Result<Vec<bool>, ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let request: serde_json::Value = self
            .get(&["projects", &id, "merge_requests", &num], &[])
            .await?;
        let refs = &request["diff_refs"];
        let (Some(base), Some(start)) = (refs["base_sha"].as_str(), refs["start_sha"].as_str())
        else {
            return Ok(vec![false; notes.len()]);
        };
        let head = refs["head_sha"].as_str().unwrap_or(sha);
        if head != sha {
            // The merge request moved on: the lines would sit on another state.
            return Ok(vec![false; notes.len()]);
        }
        let url = self.url(
            &["projects", &id, "merge_requests", &num, "discussions"],
            &[],
        );
        let mut placed = Vec::with_capacity(notes.len());
        for note in notes {
            let payload = serde_json::json!({
                "body": note.body,
                "position": {
                    "position_type": "text",
                    "base_sha": base,
                    "start_sha": start,
                    "head_sha": head,
                    "old_path": note.path,
                    "new_path": note.path,
                    "new_line": note.line,
                },
            });
            placed.push(
                match self
                    .http
                    .send(Method::POST, url.clone(), Some(&payload))
                    .await
                {
                    Ok(_) => true,
                    Err(ForgeError::Rejected { .. }) => false,
                    Err(err) => return Err(err),
                },
            );
        }
        Ok(placed)
    }

    /// A note is answered in its discussion; a reviewer's state on the conversation.
    async fn reply_review(
        &self,
        repo: &Repo,
        number: u64,
        item: &super::review::ReviewItem,
        body: &str,
    ) -> Result<(), ForgeError> {
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        if let Some(discussion) = &item.thread {
            let url = self.url(
                &[
                    "projects",
                    &id,
                    "merge_requests",
                    &num,
                    "discussions",
                    discussion,
                    "notes",
                ],
                &[],
            );
            let payload = serde_json::json!({ "body": body });
            self.http.send(Method::POST, url, Some(&payload)).await?;
            return Ok(());
        }
        let text = super::review::conversation_reply(item, body);
        self.post_comment(repo, number, IssueKind::Pull, &text)
            .await
            .map(|_| ())
    }

    async fn resolve_review(
        &self,
        repo: &Repo,
        number: u64,
        item: &super::review::ReviewItem,
    ) -> Result<bool, ForgeError> {
        let Some(discussion) = item.thread.as_deref().filter(|_| item.resolvable) else {
            return Ok(false);
        };
        let id = repo.forge_id.to_string();
        let num = number.to_string();
        let url = self.url(
            &[
                "projects",
                &id,
                "merge_requests",
                &num,
                "discussions",
                discussion,
            ],
            &[("resolved", "true".to_owned())],
        );
        self.http.send(Method::PUT, url, None).await?;
        Ok(true)
    }

    async fn label_counts(
        &self,
        repo: &Repo,
        labels: &[String],
    ) -> Result<Vec<LabelCount>, ForgeError> {
        let id = repo.forge_id.to_string();
        let mut counts = Vec::with_capacity(labels.len());
        for label in labels {
            // per_page=1: only the X-Total header matters, not the items.
            let query = [
                ("state", "opened".to_owned()),
                ("labels", label.clone()),
                ("per_page", "1".to_owned()),
            ];
            let url = self.url(&["projects", &id, "issues"], &query);
            let reply = self.http.send(Method::GET, url, None).await?;
            let open = match reply.header_u64("x-total") {
                Some(total) => total,
                // GitLab omits `X-Total` for very large result sets; count by paging instead.
                None => {
                    let q = [("state", "opened".to_owned()), ("labels", label.clone())];
                    let all: Vec<IssueDto> = self.pages(&["projects", &id, "issues"], &q).await?;
                    all.len() as u64
                }
            };
            counts.push(LabelCount {
                label: label.clone(),
                open: u32::try_from(open).unwrap_or(u32::MAX),
                url: web_url(
                    &repo.html_url,
                    &["-", "issues"],
                    &[("state", "opened"), ("label_name[]", label)],
                ),
            });
        }
        Ok(counts)
    }

    async fn open_pulls(&self, repo: &Repo) -> Result<Vec<PullStatus>, ForgeError> {
        let id = repo.forge_id.to_string();
        let numbers =
            if let Some(numbers) = super::open_items::pull_numbers(self.http.auth_id(), repo) {
                numbers
            } else {
                let list: Vec<MergeRequestDto> = self
                    .pages(
                        &["projects", &id, "merge_requests"],
                        &[("state", "opened".to_owned())],
                    )
                    .await?;
                list.into_iter().map(|item| item.iid).collect()
            };
        let mut pulls = Vec::with_capacity(numbers.len());
        for number in numbers {
            // The list omits the head pipeline; the single MR has it.
            let iid = number.to_string();
            let d: MergeRequestDto = self
                .get(&["projects", &id, "merge_requests", &iid], &[])
                .await?;
            pulls.push(PullStatus {
                number: d.iid,
                title: d.title,
                linked_issues: closing_refs(d.description.as_deref().unwrap_or_default()),
                html_url: d.web_url,
                checks: gitlab_pipeline(d.head_pipeline.as_ref().map(|p| p.status.as_str())),
                failed_checks: failed_pipeline(d.head_pipeline.as_ref(), &repo.html_url),
                mergeable: gitlab_mergeable(
                    d.detailed_merge_status.as_deref(),
                    d.merge_status.as_deref(),
                ),
                updated_at: d.updated_at,
                author_gone: d
                    .author
                    .as_ref()
                    .is_some_and(|a| deleted_account(&a.username, a.name.as_deref())),
                author: d.author.map(|a| a.username).unwrap_or_default(),
                by_orchestrator: false,
                outside_care: false,
                orphan: None,
                body: crate::model::body_excerpt(d.description.as_deref().unwrap_or_default()),
                labels: d.labels.unwrap_or_default(),
                draft: d.draft.or(d.work_in_progress).unwrap_or(false),
                fork: is_fork(d.source_project_id, d.target_project_id),
                head_branch: d.source_branch,
            });
        }
        Ok(pulls)
    }
}

impl GitLabAdapter {
    const fn branches(&self) -> super::branches::BranchAdmin<'_> {
        super::branches::BranchAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::GitLab,
        }
    }
}

/// The username in a GitLab no-reply commit email (`<id>-<username>@users.noreply.<host>`).
fn noreply_login(email: &str) -> Option<&str> {
    let (local, domain) = email.split_once('@')?;
    if !domain.to_ascii_lowercase().starts_with("users.noreply.") {
        return None;
    }
    let (id, login) = local.split_once('-')?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && !login.is_empty()).then_some(login)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noreply_login_reads_gitlab_noreply_addresses() {
        assert_eq!(
            noreply_login("42-alice@users.noreply.gitlab.example"),
            Some("alice")
        );
        assert_eq!(noreply_login("alice@example.com"), None);
        assert_eq!(noreply_login("x-alice@users.noreply.gitlab.example"), None);
        assert_eq!(noreply_login("42-@users.noreply.gitlab.example"), None);
    }

    #[test]
    fn failed_pipeline_links_its_page() {
        let failed: PipelineDto = serde_json::from_str(
            r#"{"id":7,"status":"failed","web_url":"https://gitlab.example.org/o/r/-/pipelines/7"}"#,
        )
        .expect("pipeline parses");
        let list = failed_pipeline(Some(&failed), "https://gitlab.example.org/o/r");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "pipeline");
        assert_eq!(
            list[0].url.as_deref(),
            Some("https://gitlab.example.org/o/r/-/pipelines/7")
        );
        let green: PipelineDto =
            serde_json::from_str(r#"{"status":"success"}"#).expect("pipeline parses");
        assert!(failed_pipeline(Some(&green), "https://gitlab.example.org/o/r").is_empty());
        assert!(failed_pipeline(None, "https://gitlab.example.org/o/r").is_empty());
    }

    #[test]
    fn scope_requirements() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        assert!(missing_from(&s(&["api"])).is_empty());
        assert_eq!(missing_from(&s(&["read_api"])), s(&["api"]));
        assert_eq!(missing_from(&s(&["read_user"])), s(&["read_api", "api"]));
    }
}

#[derive(Deserialize)]
struct MemberDto {
    access_level: u64,
}
