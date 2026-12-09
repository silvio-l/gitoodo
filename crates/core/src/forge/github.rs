//! GitHub adapter (REST v3, `Authorization: Bearer <PAT>`), github.com and GitHub Enterprise Server.
//!
//! Base URL: `https://github.com` (or `https://api.github.com`) talks to `https://api.github.com`;
//! any other origin is a GHES host and gets `/api/v3` appended.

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
    closing_refs, commit_status, failed_check, github_check_run, github_deleted as deleted_account,
    github_mergeable, is_fork, worst,
};
use super::url::web_url;
use crate::model::{
    CheckResult, ChecksState, Comment, FailedCheck, Issue, IssueEdit, IssueKind, IssueQuery,
    LabelCount, MergeMethod, MergeOptions, NewIssue, NewPull, PullState, PullStatus, Repo,
    RequiredChecks, User,
};
use crate::orchestration::trust::Permission;

pub(super) const API_VERSION: &str = "2022-11-28";

/// Classic-token scopes the app needs: (name shown, scopes that satisfy it).
const REQUIRED: [(&str, &[&str]); 2] = [
    ("repo", &["repo", "public_repo"]),
    ("read:user", &["read:user", "user"]),
];

/// Optional classic-token scopes beyond reading and answering (#978): deleting repositories.
const EXTRA: [&str; 1] = ["delete_repo"];

#[derive(Debug, Clone)]
pub struct GithubAdapter {
    http: HttpClient,
}

/// Map the address the user typed onto the REST API root.
pub(super) fn api_root(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return trimmed.to_owned(); // rejected by HttpClient::new
    };
    match parsed.host_str() {
        Some("github.com" | "www.github.com" | "api.github.com") => {
            "https://api.github.com".to_owned()
        }
        _ if parsed.path().trim_end_matches('/').ends_with("/api/v3") => trimmed.to_owned(),
        _ => format!("{trimmed}/api/v3"),
    }
}

impl GithubAdapter {
    fn releases(&self) -> super::release::ReleaseApi<'_> {
        super::release::ReleaseApi {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
        }
    }

    /// Every issue (no pulls) of `repo` matching `extra`, with its milestone.
    async fn managed_with(
        &self,
        repo: &Repo,
        extra: &[(&'static str, String)],
    ) -> Result<Vec<super::maintenance::ManagedIssue>, ForgeError> {
        let api = super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
        };
        api.list_with(repo, "issues", extra)
            .await?
            .into_iter()
            .filter(|raw| raw["pull_request"].is_null())
            .map(|raw| {
                let dto: IssueDto = serde_json::from_value(raw.clone())
                    .map_err(|_| ForgeError::Decode("invalid issue payload".into()))?;
                super::maintenance::managed(
                    issue_from(repo, dto),
                    &raw,
                    crate::model::ForgeKind::GitHub,
                )
            })
            .collect()
    }

    /// `base_url` is the origin as entered by the user (`https://github.com` or a GHES host).
    ///
    /// # Errors
    /// `InvalidBaseUrl` or `Unauthorized` (token not sendable as a header).
    pub fn new(base_url: &str, token: &str) -> Result<Self, ForgeError> {
        let auth = Secret::new(format!("Bearer {token}"));
        let http =
            HttpClient::new(&api_root(base_url), "Authorization", auth)?.with_extra_headers(&[
                ("Accept", "application/vnd.github+json"),
                ("X-GitHub-Api-Version", API_VERSION),
            ]);
        Ok(Self { http })
    }

    /// Repeat transient failures according to `retry` (see [`RetryPolicy`]).
    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.http = self.http.with_retry(retry);
        self
    }

    fn url(&self, segments: &[&str], query: &[(&str, String)]) -> url::Url {
        self.http.endpoint(segments, query)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<T, ForgeError> {
        self.http.get_json(self.url(segments, query)).await
    }

    async fn tree_modes(
        &self,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> Result<std::collections::HashMap<String, String>, ForgeError> {
        #[derive(Deserialize)]
        struct Entry {
            path: String,
            mode: String,
        }
        #[derive(Default, Deserialize)]
        struct Tree {
            tree: Vec<Entry>,
        }
        self.get::<Tree>(
            &["repos", owner, repo, "git", "trees", sha],
            &[("recursive", "1".into())],
        )
        .await
        .map(|tree| {
            tree.tree
                .into_iter()
                .map(|entry| (entry.path, entry.mode))
                .collect()
        })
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
                Ok(Page {
                    has_next: reply.link_has_next(),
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

    /// Fine-grained tokens send no `X-OAuth-Scopes`; probe one cheap endpoint per need instead.
    async fn probe_scopes(&self) -> Result<Vec<String>, ForgeError> {
        let probes: [(&str, &[&str]); 1] = [("repo", &["user", "repos"])];
        let mut missing = Vec::new();
        for (scope, path) in probes {
            let query = [("per_page", "1".to_owned())];
            let probe = self
                .http
                .send(Method::GET, self.url(path, &query), None)
                .await;
            match probe {
                Ok(_) | Err(ForgeError::NotFound) => {}
                Err(ForgeError::Forbidden { .. }) => missing.push(scope.to_owned()),
                Err(other) => return Err(other),
            }
        }
        Ok(missing)
    }
}

fn split_repo(repo: &Repo) -> Result<(&str, &str), ForgeError> {
    repo.full_name.split_once('/').ok_or(ForgeError::NotFound)
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

#[derive(Deserialize)]
struct UserDto {
    login: String,
    name: Option<String>,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct OwnerDto {
    login: String,
    /// `10137` for the placeholder of deleted accounts ([`deleted_account`]).
    #[serde(default)]
    id: Option<u64>,
}

#[derive(Deserialize)]
struct RepoDto {
    full_name: String,
    id: u64,
    html_url: String,
    owner: OwnerDto,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Deserialize)]
struct LabelDto {
    name: String,
}

#[derive(Deserialize)]
struct IssueDto {
    number: u64,
    title: String,
    body: Option<String>,
    labels: Option<Vec<LabelDto>>,
    assignees: Option<Vec<OwnerDto>>,
    user: Option<OwnerDto>,
    comments: Option<u32>,
    state: String,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    closed_at: Option<OffsetDateTime>,
    html_url: String,
    pull_request: Option<serde_json::Value>,
    /// `completed`, `not_planned`, `duplicate` or `reopened`; absent on older servers and pulls.
    #[serde(default)]
    state_reason: Option<String>,
}

#[derive(Deserialize)]
struct PullDto {
    number: u64,
    title: String,
    body: Option<String>,
    #[serde(default)]
    labels: Option<Vec<LabelDto>>,
    html_url: String,
    head: HeadDto,
    /// The target branch; only its repository is read (#2376).
    #[serde(default)]
    base: Option<PullBaseRepoDto>,
    #[serde(default)]
    draft: Option<bool>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    updated_at: Option<OffsetDateTime>,
    user: Option<OwnerDto>,
}

#[derive(Deserialize)]
struct HeadDto {
    sha: String,
    /// The branch name; absent in some older payloads.
    #[serde(default, rename = "ref")]
    branch: String,
    /// The repository the branch lives in; `null` for a deleted fork.
    #[serde(default)]
    repo: Option<RepoIdDto>,
}

#[derive(Deserialize)]
struct PullBaseRepoDto {
    #[serde(default)]
    repo: Option<RepoIdDto>,
}

#[derive(Deserialize)]
struct RepoIdDto {
    id: u64,
}

/// The single-pull payload; only it carries the computed mergeability.
#[derive(Deserialize)]
struct DetailedPull {
    #[serde(flatten)]
    pull: PullDto,
    #[serde(flatten)]
    detail: PullDetailDto,
}

#[derive(Deserialize)]
struct PullDetailDto {
    mergeable: Option<bool>,
    mergeable_state: Option<String>,
}

#[derive(Deserialize)]
struct CombinedStatusDto {
    state: Option<String>,
    total_count: Option<u64>,
    #[serde(default)]
    statuses: Vec<StatusDto>,
}

#[derive(Deserialize)]
struct StatusDto {
    context: String,
    state: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    target_url: Option<String>,
}

#[derive(Deserialize)]
struct CheckRunsDto {
    check_runs: Vec<CheckRunDto>,
}

#[derive(Deserialize)]
struct CheckRunDto {
    #[serde(default)]
    name: String,
    status: String,
    conclusion: Option<String>,
    /// The run page on the CI side (Actions job or the app's own page).
    #[serde(default)]
    details_url: Option<String>,
    /// The check run page on GitHub.
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    output: Option<CheckOutputDto>,
}

#[derive(Deserialize)]
struct CheckOutputDto {
    #[serde(default)]
    title: Option<String>,
}

/// The failed statuses and check runs of a head commit, statuses first.
fn failed_checks(statuses: &[StatusDto], runs: &[CheckRunDto], repo_url: &str) -> Vec<FailedCheck> {
    let from_statuses = statuses
        .iter()
        .filter(|s| commit_status(&s.state, 1) == ChecksState::Failure)
        .map(|s| {
            failed_check(
                &s.context,
                s.description.as_deref(),
                s.target_url.as_deref(),
                repo_url,
            )
        });
    let from_runs = runs
        .iter()
        .filter(|r| github_check_run(&r.status, r.conclusion.as_deref()) == ChecksState::Failure)
        .map(|r| {
            failed_check(
                &r.name,
                r.output.as_ref().and_then(|o| o.title.as_deref()),
                r.details_url.as_deref().or(r.html_url.as_deref()),
                repo_url,
            )
        });
    from_statuses.chain(from_runs).collect()
}

/// Open/closed/merged state of a pull.
#[derive(Deserialize)]
struct PullStateDto {
    state: String,
    #[serde(default)]
    merged: bool,
}

/// Head commit and base branch of a pull.
#[derive(Deserialize)]
struct PullRefsDto {
    head: HeadDto,
    base: BaseDto,
}

#[derive(Deserialize)]
struct BaseDto {
    #[serde(rename = "ref")]
    name: String,
}

#[derive(Deserialize)]
struct RepoMergeDto {
    #[serde(default)]
    allow_merge_commit: bool,
    #[serde(default)]
    allow_squash_merge: bool,
    #[serde(default)]
    allow_rebase_merge: bool,
    #[serde(default)]
    allow_auto_merge: bool,
}

#[derive(Deserialize)]
struct NodeDto {
    node_id: String,
}

#[derive(Deserialize)]
struct CompareDto {
    behind_by: u64,
}

#[derive(Deserialize)]
struct GraphqlDto {
    #[serde(default)]
    errors: Vec<GraphqlErrorDto>,
}

#[derive(Deserialize)]
struct GraphqlErrorDto {
    message: String,
}

fn merge_method(method: MergeMethod) -> Result<&'static str, ForgeError> {
    match method {
        MergeMethod::Merge => Ok("merge"),
        MergeMethod::Squash => Ok("squash"),
        MergeMethod::Rebase => Ok("rebase"),
        MergeMethod::FastForward => Err(ForgeError::Rejected {
            status: 405,
            message: "GitHub has no fast-forward-only merge".to_owned(),
        }),
    }
}

#[derive(Deserialize)]
struct NumberDto {
    number: u64,
}

/// Branch protection's `required_status_checks`: `contexts` is the legacy list, `checks` the
/// current one; both may carry the same names.
#[derive(Deserialize)]
struct RequiredStatusChecksDto {
    #[serde(default)]
    contexts: Vec<String>,
    #[serde(default)]
    checks: Vec<RequiredCheckDto>,
}

#[derive(Deserialize)]
struct RequiredCheckDto {
    context: String,
}

/// One rule of `GET /repos/{o}/{r}/rules/branches/{branch}` (rulesets that apply to the branch).
#[derive(Deserialize)]
struct BranchRuleDto {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    parameters: Option<RuleParametersDto>,
}

#[derive(Deserialize)]
struct RuleParametersDto {
    #[serde(default)]
    required_status_checks: Vec<RequiredCheckDto>,
}

/// One issue of `GET …/issues/{n}/dependencies/blocked_by`.
#[derive(Deserialize)]
struct BlockerDto {
    /// The issue's id, which the removal names (not its number).
    #[serde(default)]
    id: u64,
    number: u64,
    #[serde(default)]
    repository_url: String,
}

/// `owner/name` from an API repository URL (`…/repos/owner/name`), else `repo`'s own name.
fn blocker_repo(url: &str, repo: &Repo) -> String {
    url.rsplit_once("/repos/")
        .map(|(_, path)| path.trim_end_matches('/'))
        .filter(|path| path.split('/').count() == 2)
        .map_or_else(|| repo.full_name.clone(), str::to_owned)
}

#[derive(Deserialize)]
struct CommentDto {
    id: u64,
    user: Option<OwnerDto>,
    body: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    html_url: Option<String>,
}

impl From<UserDto> for User {
    fn from(u: UserDto) -> Self {
        Self {
            login: u.login,
            display_name: non_empty(u.name),
            avatar_url: non_empty(u.avatar_url),
        }
    }
}

impl From<RepoDto> for Repo {
    fn from(r: RepoDto) -> Self {
        Self {
            full_name: r.full_name,
            owner: r.owner.login,
            size_kb: r.size,
            forge_id: r.id,
            html_url: r.html_url,
        }
    }
}

/// A closed issue or pull of the list payload, with its closing time and whether it was merged.
fn closed_from(repo: &Repo, d: IssueDto) -> crate::model::ClosedIssue {
    let merged = d
        .pull_request
        .as_ref()
        .is_some_and(|p| p.get("merged_at").is_some_and(|v| !v.is_null()));
    let closed_at = d.closed_at;
    let reason = if d.pull_request.is_some() {
        None
    } else {
        crate::model::CloseReason::from_state_reason(d.state_reason.as_deref())
    };
    crate::model::ClosedIssue {
        issue: issue_from(repo, d),
        closed_at,
        merged,
        reason,
    }
}

/// The search API's count of one query; only `total_count` is read.
#[derive(Deserialize)]
struct SearchCountDto {
    total_count: u64,
}

fn issue_from(repo: &Repo, d: IssueDto) -> Issue {
    Issue {
        repo: repo.full_name.clone(),
        number: d.number,
        kind: if d.pull_request.is_some() {
            IssueKind::Pull
        } else {
            IssueKind::Issue
        },
        title: d.title,
        body: d.body.unwrap_or_default(),
        labels: d
            .labels
            .unwrap_or_default()
            .into_iter()
            .map(|l| l.name)
            .collect(),
        assignees: d
            .assignees
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.login)
            .collect(),
        author: d.user.map(|u| u.login).unwrap_or_default(),
        // Not in the list payload; the sync layer derives it from `list_comments`.
        last_commenter: None,
        comments: d.comments.unwrap_or(0),
        open: d.state == "open",
        updated_at: d.updated_at,
        html_url: d.html_url,
    }
}

fn comment_from(d: CommentDto) -> Comment {
    Comment {
        id: d.id,
        author: d.user.map(|u| u.login).unwrap_or_default(),
        body: d.body.unwrap_or_default(),
        created_at: d.created_at,
        html_url: d.html_url.unwrap_or_default(),
    }
}

fn issue_filter(query: &IssueQuery) -> Vec<(&'static str, String)> {
    let mut q = vec![("state", "open".to_owned())];
    if !query.labels.is_empty() {
        q.push(("labels", query.labels.join(",")));
    }
    if let Some(assignee) = &query.assignee {
        q.push(("assignee", assignee.clone()));
    }
    q
}

/// The optional scopes of [`EXTRA`] a classic token's granted scopes lack.
fn extra_missing_from_header(granted: &str) -> Vec<String> {
    let have: Vec<&str> = granted.split(',').map(str::trim).collect();
    EXTRA
        .iter()
        .filter(|s| !have.contains(s))
        .map(|s| (*s).to_owned())
        .collect()
}

/// Requirements a classic token's granted scopes do not satisfy.
fn missing_from_header(granted: &str) -> Vec<String> {
    let have: Vec<&str> = granted.split(',').map(str::trim).collect();
    REQUIRED
        .iter()
        .filter(|(_, ok)| !ok.iter().any(|s| have.contains(s)))
        .map(|(name, _)| (*name).to_owned())
        .collect()
}

#[async_trait]
impl ForgeAdapter for GithubAdapter {
    async fn recent_threads(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::loops::ThreadHead>, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
        }
        .recent_threads(repo, since)
        .await
    }

    async fn recent_threads_page(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
        page: u32,
    ) -> Result<crate::metrics::loops::ListingPage<crate::metrics::loops::ThreadHead>, ForgeError>
    {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
        }
        .recent_threads_page(repo, since, page)
        .await
    }

    async fn repo_comments_page(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
        page: u32,
    ) -> Result<crate::metrics::loops::ListingPage<(u64, Comment)>, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
        }
        .repo_comments_page(repo, since, page)
        .await
    }

    async fn closed_issue_times(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::IssueTimes>, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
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
        let filter = super::release::milestone_filter(crate::model::ForgeKind::GitHub, milestone);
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
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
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

    async fn open_pulls_into(
        &self,
        repo: &Repo,
        base: &str,
        limit: usize,
    ) -> Result<Vec<u64>, ForgeError> {
        self.branches().open_into(repo, base, limit).await
    }

    async fn delete_remote_branch(&self, repo: &Repo, branch: &str) -> Result<(), ForgeError> {
        self.branches().delete(repo, branch).await
    }

    async fn repo_current_name(&self, full_name: &str) -> Result<Option<String>, ForgeError> {
        super::settings::RepoAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
        }
        .rules(repo, branch)
        .await
    }

    async fn create_repo(&self, new: &super::setup::NewRepo) -> Result<Repo, ForgeError> {
        super::setup::RepoSetup {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
        }
        .put_label(repo, existing, label)
        .await
    }

    async fn label_usage(&self, repo: &Repo, label: &str) -> Result<u64, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
        }
        .delete_label(repo, label)
        .await
    }

    async fn close_milestone(&self, repo: &Repo, id: u64) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
        }
        .close_milestone(repo, id)
        .await
    }

    async fn create_milestone(&self, repo: &Repo, title: &str) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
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
            kind: crate::model::ForgeKind::GitHub,
        }
        .set_milestone(repo, number, milestone)
        .await
    }

    async fn user_permission(&self, repo: &Repo, login: &str) -> Result<Permission, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let dto: PermissionDto = self
            .get(
                &["repos", owner, name, "collaborators", login, "permission"],
                &[],
            )
            .await?;
        Ok(Permission::from_repo_role(&dto.permission))
    }

    async fn label_adder(
        &self,
        repo: &Repo,
        number: u64,
        labels: &[String],
    ) -> Result<Option<String>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let events: Vec<serde_json::Value> = self
            .pages(&["repos", owner, name, "issues", &number, "events"], &[])
            .await?;
        Ok(super::pulls::label_adder(&events, labels))
    }

    async fn commit_date(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Option<time::OffsetDateTime>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let commit: serde_json::Value = self
            .get(&["repos", owner, name, "commits", sha], &[])
            .await?;
        Ok(super::pulls::commit_date(&commit))
    }

    async fn pull_opened(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<time::OffsetDateTime>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let pull: serde_json::Value = self
            .get(&["repos", owner, name, "pulls", &number], &[])
            .await?;
        Ok(super::pulls::opened(&pull))
    }

    async fn org_member(&self, repo: &Repo, login: &str) -> Result<bool, ForgeError> {
        let (owner, _) = split_repo(repo)?;
        // 204: member; 404: not a member, or the owner is a person and no organisation.
        match self
            .http
            .send(
                Method::GET,
                self.url(&["orgs", owner, "members", login], &[]),
                None,
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(ForgeError::NotFound) => Ok(false),
            Err(other) => Err(other),
        }
    }

    async fn current_user(&self) -> Result<User, ForgeError> {
        Ok(self.get::<UserDto>(&["user"], &[]).await?.into())
    }

    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        let reply = self
            .http
            .send(Method::GET, self.url(&["user"], &[]), None)
            .await?;
        match reply.headers.get("x-oauth-scopes").map(|v| v.to_str()) {
            Some(Ok(granted)) => Ok(missing_from_header(granted)),
            Some(Err(_)) => Err(ForgeError::Decode(
                "unreadable X-OAuth-Scopes header".into(),
            )),
            None => self.probe_scopes().await,
        }
    }

    async fn missing_extra_scopes(&self) -> Result<Vec<String>, ForgeError> {
        let reply = self
            .http
            .send(Method::GET, self.url(&["user"], &[]), None)
            .await?;
        // Fine-grained tokens and apps send no scope list; their permissions are not revealed.
        Ok(reply
            .headers
            .get("x-oauth-scopes")
            .and_then(|v| v.to_str().ok())
            .map(extra_missing_from_header)
            .unwrap_or_default())
    }

    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        let dtos: Vec<RepoDto> = self.pages(&["user", "repos"], &[]).await?;
        Ok(dtos.into_iter().map(Repo::from).collect())
    }

    async fn list_issues(&self, repo: &Repo, query: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        // This endpoint returns pulls too; `pull_request` tells them apart.
        let dtos: Vec<IssueDto> = self
            .pages(&["repos", owner, name, "issues"], &issue_filter(query))
            .await?;
        Ok(dtos
            .into_iter()
            .map(|d| issue_from(repo, d))
            .filter(|i| query.kind.is_none_or(|k| k == i.kind))
            .collect())
    }

    async fn open_items(&self, repo: &Repo) -> Result<Vec<Issue>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let key = format!("{} {}", self.http.auth_id(), repo.html_url);
        let path = ["repos", owner, name, "issues"];
        // This endpoint returns pulls too; `pull_request` tells them apart.
        let listed = |query: Vec<(&'static str, String)>| async move {
            let (dtos, date) = self.pages_dated::<IssueDto>(&path, &query).await?;
            Ok(super::open_items::Listed {
                items: dtos.into_iter().map(|d| issue_from(repo, d)).collect(),
                date,
            })
        };
        super::open_items::read(
            &key,
            || listed(vec![("state", "open".to_owned())]),
            |since| listed(vec![("state", "all".to_owned()), ("since", since)]),
        )
        .await
    }

    async fn closed_page(
        &self,
        repo: &Repo,
        page: u32,
    ) -> Result<crate::model::IssuePage, ForgeError> {
        self.closed_listing(repo, page, true).await
    }

    async fn closed_page_uncounted(
        &self,
        repo: &Repo,
        page: u32,
    ) -> Result<crate::model::IssuePage, ForgeError> {
        self.closed_listing(repo, page, false).await
    }

    // GitHub serves pulls through the issues endpoints, so `kind` needs no routing here.
    async fn get_issue(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
    ) -> Result<Issue, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let dto: IssueDto = self
            .get(&["repos", owner, name, "issues", &number], &[])
            .await?;
        Ok(issue_from(repo, dto))
    }

    async fn list_comments(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let dtos: Vec<CommentDto> = self
            .pages(&["repos", owner, name, "issues", &number, "comments"], &[])
            .await?;
        Ok(dtos.into_iter().map(comment_from).collect())
    }

    async fn issue_blockers(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<(String, u64)>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        // A server without issue dependencies answers 404.
        match self
            .pages::<BlockerDto>(
                &[
                    "repos",
                    owner,
                    name,
                    "issues",
                    &number,
                    "dependencies",
                    "blocked_by",
                ],
                &[],
            )
            .await
        {
            Ok(dtos) => Ok(dtos
                .into_iter()
                .map(|d| (blocker_repo(&d.repository_url, repo), d.number))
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
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let path = [
            "repos",
            owner,
            name,
            "issues",
            &number,
            "dependencies",
            "blocked_by",
        ];
        // The removal names the blocking issue by its id, which only the listing gives.
        let listed: Vec<BlockerDto> = self.pages(&path, &[]).await?;
        let Some(found) = listed
            .into_iter()
            .find(|d| d.number == blocker.1 && blocker_repo(&d.repository_url, repo) == blocker.0)
        else {
            return Ok(());
        };
        let id = found.id.to_string();
        let mut target = path.to_vec();
        target.push(&id);
        self.http
            .send(Method::DELETE, self.url(&target, &[]), None)
            .await?;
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
            let (owner, name) = split_repo(repo)?;
            let number = number.to_string();
            let url = self.url(&["repos", owner, name, "issues", &number, "comments"], &[]);
            let payload = serde_json::json!({ "body": body });
            let reply = self.http.send(Method::POST, url, Some(&payload)).await?;
            Ok(comment_from(reply.json::<CommentDto>()?))
        })
        .await
    }

    async fn edit_comment(
        &self,
        repo: &Repo,
        _number: u64,
        _kind: IssueKind,
        id: u64,
        body: &str,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let id = id.to_string();
        let url = self.url(&["repos", owner, name, "issues", "comments", &id], &[]);
        let payload = serde_json::json!({ "body": body });
        self.http.send(Method::PATCH, url, Some(&payload)).await?;
        Ok(())
    }

    async fn close_issue(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        // Pulls are issues on this API: the same endpoint closes both.
        let url = self.url(&["repos", owner, name, "issues", &number], &[]);
        let payload = serde_json::json!({ "state": "closed" });
        self.http.send(Method::PATCH, url, Some(&payload)).await?;
        Ok(())
    }

    async fn reopen_issue(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "issues", &number], &[]);
        let payload = serde_json::json!({ "state": "open" });
        self.http.send(Method::PATCH, url, Some(&payload)).await?;
        Ok(())
    }

    async fn add_labels(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        if labels.is_empty() {
            return Ok(());
        }
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "issues", &number, "labels"], &[]);
        let payload = serde_json::json!({ "labels": labels });
        self.http.send(Method::POST, url, Some(&payload)).await?;
        Ok(())
    }

    async fn remove_label(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
        label: &str,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(
            &["repos", owner, name, "issues", &number, "labels", label],
            &[],
        );
        // 404: the label is not set on the issue (or does not exist) — nothing to remove.
        match self.http.send(Method::DELETE, url, None).await {
            Ok(_) | Err(ForgeError::NotFound) => Ok(()),
            Err(err) => Err(err),
        }
    }

    async fn set_assignees(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
        assignees: &[String],
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "issues", &number], &[]);
        let payload = serde_json::json!({ "assignees": assignees });
        self.http.send(Method::PATCH, url, Some(&payload)).await?;
        Ok(())
    }

    /// `POST …/assignees` adds without touching the others, so two dispatchers never drop each
    /// other's assignee.
    async fn add_assignee(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
        login: &str,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "issues", &number, "assignees"], &[]);
        let payload = serde_json::json!({ "assignees": [login] });
        self.http.send(Method::POST, url, Some(&payload)).await?;
        Ok(())
    }

    async fn remove_assignee(
        &self,
        repo: &Repo,
        number: u64,
        _kind: IssueKind,
        login: &str,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "issues", &number, "assignees"], &[]);
        let payload = serde_json::json!({ "assignees": [login] });
        self.http.send(Method::DELETE, url, Some(&payload)).await?;
        Ok(())
    }

    async fn create_issue(&self, repo: &Repo, new: &NewIssue) -> Result<Issue, ForgeError> {
        super::once::issue(self, self.http.auth_id(), repo, new, async {
            let (owner, name) = split_repo(repo)?;
            let url = self.url(&["repos", owner, name, "issues"], &[]);
            let payload = serde_json::json!({
                "title": new.title,
                "body": new.body,
                "labels": new.labels,
                "assignees": new.assignees,
            });
            let reply = self.http.send(Method::POST, url, Some(&payload)).await?;
            Ok(issue_from(repo, reply.json::<IssueDto>()?))
        })
        .await
    }

    async fn update_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        edit: &IssueEdit,
    ) -> Result<Issue, ForgeError> {
        if edit.title.is_none() && edit.body.is_none() {
            return self.get_issue(repo, number, kind).await;
        }
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "issues", &number], &[]);
        let mut payload = serde_json::Map::new();
        if let Some(title) = &edit.title {
            payload.insert("title".into(), title.clone().into());
        }
        if let Some(body) = &edit.body {
            payload.insert("body".into(), body.clone().into());
        }
        let payload = serde_json::Value::Object(payload);
        let reply = self.http.send(Method::PATCH, url, Some(&payload)).await?;
        Ok(issue_from(repo, reply.json::<IssueDto>()?))
    }

    async fn open_pull(&self, repo: &Repo, new: &NewPull) -> Result<Issue, ForgeError> {
        super::once::pull(self, self.http.auth_id(), repo, new, async {
            let (owner, name) = split_repo(repo)?;
            let url = self.url(&["repos", owner, name, "pulls"], &[]);
            let payload = serde_json::json!({
                "title": new.title,
                "body": new.body,
                "head": new.head,
                "base": new.base,
            });
            let reply = self.http.send(Method::POST, url, Some(&payload)).await?;
            let created: NumberDto = reply.json()?;
            self.get_issue(repo, created.number, IssueKind::Pull).await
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
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "pulls", &number, "merge"], &[]);
        let mut payload = serde_json::json!({ "merge_method": merge_method(method)? });
        if let Some(sha) = head_sha {
            payload["sha"] = sha.into();
        }
        self.http.send(Method::PUT, url, Some(&payload)).await?;
        Ok(())
    }

    async fn pull_state(&self, repo: &Repo, number: u64) -> Result<PullState, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let d: PullStateDto = self
            .get(&["repos", owner, name, "pulls", &number], &[])
            .await?;
        Ok(if d.merged {
            PullState::Merged
        } else if d.state == "open" {
            PullState::Open
        } else {
            PullState::Closed
        })
    }

    async fn pull_head_sha(&self, repo: &Repo, number: u64) -> Result<String, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let refs: PullRefsDto = self
            .get(&["repos", owner, name, "pulls", &number], &[])
            .await?;
        Ok(refs.head.sha)
    }

    async fn pull_base_branch(&self, repo: &Repo, number: u64) -> Result<String, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let refs: PullRefsDto = self
            .get(&["repos", owner, name, "pulls", &number], &[])
            .await?;
        Ok(refs.base.name)
    }

    async fn pull_changed_files(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<u64>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let d: super::pulls::PullDiffDto = self
            .get(&["repos", owner, name, "pulls", &number], &[])
            .await?;
        Ok(d.changed_files())
    }

    async fn pull_files(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<super::pulls::PullFiles>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let pull: super::pulls::PullDiffDto = self
            .get(&["repos", owner, name, "pulls", &number], &[])
            .await?;
        let entries = self
            .pages(&["repos", owner, name, "pulls", &number, "files"], &[])
            .await?;
        Ok(Some(super::pulls::PullFiles::read(
            entries,
            pull.listed_files(),
            Some(3000),
        )))
    }

    async fn merge_options(&self, repo: &Repo) -> Result<MergeOptions, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let d: RepoMergeDto = self.get(&["repos", owner, name], &[]).await?;
        let allowed = [
            (d.allow_merge_commit, MergeMethod::Merge),
            (d.allow_squash_merge, MergeMethod::Squash),
            (d.allow_rebase_merge, MergeMethod::Rebase),
        ];
        Ok(MergeOptions {
            methods: allowed
                .into_iter()
                .filter_map(|(on, method)| on.then_some(method))
                .collect(),
            auto_merge: d.allow_auto_merge,
            linear: false,
        })
    }

    /// Auto-merge exists only in GraphQL, addressed by the pull's node id.
    async fn enable_auto_merge(
        &self,
        repo: &Repo,
        number: u64,
        method: MergeMethod,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let num = number.to_string();
        let pull: NodeDto = self
            .get(&["repos", owner, name, "pulls", &num], &[])
            .await?;
        let how = merge_method(method)?.to_ascii_uppercase();
        let payload = serde_json::json!({
            "query": "mutation($id: ID!, $method: PullRequestMergeMethod!) { \
                      enablePullRequestAutoMerge(input: {pullRequestId: $id, mergeMethod: $method}) \
                      { clientMutationId } }",
            "variables": { "id": pull.node_id, "method": how },
        });
        let reply = self
            .http
            .send(Method::POST, self.url(&["graphql"], &[]), Some(&payload))
            .await?;
        // GraphQL reports refusals with status 200 and an `errors` list.
        let answer: GraphqlDto = reply.json()?;
        match answer.errors.into_iter().next() {
            Some(first) => Err(ForgeError::Rejected {
                status: 422,
                message: first.message,
            }),
            None => Ok(()),
        }
    }

    async fn is_up_to_date(&self, repo: &Repo, number: u64) -> Result<bool, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let num = number.to_string();
        let refs: PullRefsDto = self
            .get(&["repos", owner, name, "pulls", &num], &[])
            .await?;
        let basehead = format!("{}...{}", refs.base.name, refs.head.sha);
        let cmp: CompareDto = self
            .get(&["repos", owner, name, "compare", &basehead], &[])
            .await?;
        Ok(cmp.behind_by == 0)
    }

    /// The job id stands in the check's details link; the API answers its log with a redirect
    /// to signed storage, read without the token ([`HttpClient::log_tail`]).
    async fn failed_job_logs(
        &self,
        repo: &Repo,
        checks: &[FailedCheck],
        max_jobs: usize,
        keep: usize,
    ) -> Result<Vec<JobLog>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let mut logs = Vec::new();
        for check in checks {
            if logs.len() >= max_jobs {
                break;
            }
            let Some(id) = check
                .url
                .as_deref()
                .and_then(|link| check_logs::github_job(link, &repo.full_name))
            else {
                continue;
            };
            let url = self.url(
                &[
                    "repos",
                    owner,
                    name,
                    "actions",
                    "jobs",
                    &id.to_string(),
                    "logs",
                ],
                &[],
            );
            match self.http.log_tail(url, keep).await {
                Ok(raw) => logs.push(JobLog {
                    name: check.name.clone(),
                    raw,
                }),
                Err(err) => tracing::debug!(category = err.category(), "check log unread"),
            }
        }
        Ok(logs)
    }

    async fn check_history(&self, repo: &Repo, sha: &str) -> Result<Vec<CheckResult>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let mut reported: Vec<CheckResult> = Vec::new();
        match self
            .get::<Vec<StatusDto>>(
                &["repos", owner, name, "commits", sha, "statuses"],
                &[("per_page", PAGE_LIMIT.to_string())],
            )
            .await
        {
            Ok(list) => reported.extend(list.iter().map(|st| CheckResult {
                name: st.context.clone(),
                state: commit_status(&st.state, 1),
            })),
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => {}
            Err(err) => return Err(err),
        }
        match self
            .get::<CheckRunsDto>(
                &["repos", owner, name, "commits", sha, "check-runs"],
                &[
                    ("per_page", PAGE_LIMIT.to_string()),
                    ("filter", "all".to_owned()),
                ],
            )
            .await
        {
            Ok(r) => reported.extend(r.check_runs.iter().map(|run| CheckResult {
                name: run.name.clone(),
                state: github_check_run(&run.status, run.conclusion.as_deref()),
            })),
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => {}
            Err(err) => return Err(err),
        }
        Ok(reported)
    }

    async fn commit_checks(&self, repo: &Repo, sha: &str) -> Result<Vec<CheckResult>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let mut reported: Vec<CheckResult> = Vec::new();
        match self
            .get::<CombinedStatusDto>(&["repos", owner, name, "commits", sha, "status"], &[])
            .await
        {
            Ok(s) => reported.extend(s.statuses.iter().map(|st| CheckResult {
                name: st.context.clone(),
                state: commit_status(&st.state, 1),
            })),
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => {}
            Err(err) => return Err(err),
        }
        match self
            .get::<CheckRunsDto>(
                &["repos", owner, name, "commits", sha, "check-runs"],
                &[("per_page", PAGE_LIMIT.to_string())],
            )
            .await
        {
            Ok(r) => reported.extend(r.check_runs.iter().map(|run| CheckResult {
                name: run.name.clone(),
                state: github_check_run(&run.status, run.conclusion.as_deref()),
            })),
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => {}
            Err(err) => return Err(err),
        }
        Ok(reported)
    }

    async fn required_checks(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<RequiredChecks, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let refs: PullRefsDto = self
            .get(&["repos", owner, name, "pulls", &number], &[])
            .await?;
        let reported = self.commit_checks(repo, &refs.head.sha).await?;

        let protection = self
            .get::<RequiredStatusChecksDto>(
                &[
                    "repos",
                    owner,
                    name,
                    "branches",
                    &refs.base.name,
                    "protection",
                    "required_status_checks",
                ],
                &[],
            )
            .await;
        // `None`: reading the classic protection needs admin rights and was refused.
        let classic: Option<Vec<String>> = match protection {
            Ok(p) => {
                let mut names = p.contexts;
                names.extend(p.checks.into_iter().map(|c| c.context));
                Some(names)
            }
            // 404: no classic protection on the branch (rulesets may still require checks).
            Err(ForgeError::NotFound) => Some(Vec::new()),
            Err(ForgeError::Forbidden { .. }) => None,
            Err(err) => return Err(err),
        };
        // Rulesets apply on top of the classic protection; reading them needs only read access.
        let from_rulesets: Vec<String> = match self
            .get::<Vec<BranchRuleDto>>(
                &["repos", owner, name, "rules", "branches", &refs.base.name],
                &[],
            )
            .await
        {
            Ok(rules) => rules
                .into_iter()
                .filter(|r| r.kind == "required_status_checks")
                .filter_map(|r| r.parameters)
                .flat_map(|p| p.required_status_checks)
                .map(|c| c.context)
                .collect(),
            // Older GitHub Enterprise servers have no rulesets; a token may not see them.
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Vec::new(),
            Err(err) => return Err(err),
        };
        let Some(mut wanted) = classic else {
            // The protection is hidden: every reported check gates, plus what the rulesets name.
            return Ok(RequiredChecks {
                required_known: false,
                checks: reported.clone(),
                reported,
            }
            .with_extra(&from_rulesets));
        };
        wanted.extend(from_rulesets);
        wanted.sort();
        wanted.dedup();
        let checks = wanted
            .into_iter()
            .map(|context| {
                // A context can be reported twice (status and check run): the worst one counts.
                let state = reported
                    .iter()
                    .filter(|c| c.name == context)
                    .map(|c| c.state)
                    .reduce(worst)
                    .unwrap_or(ChecksState::Pending);
                CheckResult {
                    name: context,
                    state,
                }
            })
            .collect();
        Ok(RequiredChecks {
            required_known: true,
            checks,
            reported,
        })
    }

    async fn review_feedback(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<super::review::ReviewItem>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let num = number.to_string();
        let reviews: Vec<serde_json::Value> = self
            .pages(&["repos", owner, name, "pulls", &num, "reviews"], &[])
            .await?;
        let lines: Vec<serde_json::Value> = self
            .pages(&["repos", owner, name, "pulls", &num, "comments"], &[])
            .await?;
        let conversation = self.list_comments(repo, number, IssueKind::Pull).await?;
        Ok(super::review::from_github(&reviews, &lines, &conversation))
    }

    async fn set_commit_status(
        &self,
        repo: &Repo,
        sha: &str,
        status: &super::review::CommitStatus,
    ) -> Result<(), ForgeError> {
        use crate::pr_review::report::StatusState;
        let (owner, name) = split_repo(repo)?;
        let url = self.url(&["repos", owner, name, "statuses", sha], &[]);
        let state = match status.state {
            StatusState::Pending => "pending",
            StatusState::Success => "success",
            StatusState::Failure => "failure",
            StatusState::Error => "error",
        };
        let mut payload = serde_json::json!({
            "state": state,
            "context": status.context,
            "description": status.description,
        });
        if status.target_url.starts_with("https://") || status.target_url.starts_with("http://") {
            payload["target_url"] = serde_json::Value::String(status.target_url.clone());
        }
        self.http.send(Method::POST, url, Some(&payload)).await?;
        Ok(())
    }

    /// One review with every note on the right side of the diff; a refused review (a line
    /// outside the diff) is posted note by note as single line comments.
    async fn post_line_review(
        &self,
        repo: &Repo,
        number: u64,
        sha: &str,
        body: &str,
        notes: &[super::review::LineNote],
    ) -> Result<Vec<bool>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let num = number.to_string();
        let comment = |note: &super::review::LineNote| {
            let mut value = serde_json::json!({
                "path": note.path,
                "body": note.body,
                "line": note.line,
                "side": "RIGHT",
            });
            if let Some(start) = note.start_line.filter(|s| *s < note.line) {
                value["start_line"] = start.into();
                value["start_side"] = "RIGHT".into();
            }
            value
        };
        let url = self.url(&["repos", owner, name, "pulls", &num, "reviews"], &[]);
        let payload = serde_json::json!({
            "commit_id": sha,
            "body": body,
            "event": "COMMENT",
            "comments": notes.iter().map(comment).collect::<Vec<_>>(),
        });
        match self.http.send(Method::POST, url, Some(&payload)).await {
            Ok(_) => return Ok(vec![true; notes.len()]),
            Err(ForgeError::Rejected { .. }) => {}
            Err(err) => return Err(err),
        }
        let single = self.url(&["repos", owner, name, "pulls", &num, "comments"], &[]);
        let mut placed = Vec::with_capacity(notes.len());
        for note in notes {
            let mut one = comment(note);
            one["commit_id"] = sha.into();
            placed.push(
                match self
                    .http
                    .send(Method::POST, single.clone(), Some(&one))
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

    /// A line comment is answered in its thread; anything else on the conversation.
    async fn reply_review(
        &self,
        repo: &Repo,
        number: u64,
        item: &super::review::ReviewItem,
        body: &str,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let num = number.to_string();
        match (&item.kind, &item.thread) {
            (super::review::ReviewKind::Line, Some(root)) => {
                let url = self.url(
                    &[
                        "repos", owner, name, "pulls", &num, "comments", root, "replies",
                    ],
                    &[],
                );
                let payload = serde_json::json!({ "body": body });
                self.http.send(Method::POST, url, Some(&payload)).await?;
            }
            _ => {
                let text = super::review::conversation_reply(item, body);
                self.post_comment(repo, number, IssueKind::Pull, &text)
                    .await?;
            }
        }
        Ok(())
    }

    /// Review threads resolve only in GraphQL, addressed by the thread's node id: the thread
    /// whose first comment is the item's thread root.
    async fn resolve_review(
        &self,
        repo: &Repo,
        number: u64,
        item: &super::review::ReviewItem,
    ) -> Result<bool, ForgeError> {
        let Some(root) = item.thread.as_deref().and_then(|r| r.parse::<u64>().ok()) else {
            return Ok(false);
        };
        if item.kind != super::review::ReviewKind::Line {
            return Ok(false);
        }
        let (owner, name) = split_repo(repo)?;
        let query = serde_json::json!({
            "query": "query($owner: String!, $name: String!, $number: Int!) { \
                      repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
                      reviewThreads(first: 100) { nodes { id isResolved \
                      comments(first: 1) { nodes { databaseId } } } } } } }",
            "variables": { "owner": owner, "name": name, "number": number },
        });
        let reply = self
            .http
            .send(Method::POST, self.url(&["graphql"], &[]), Some(&query))
            .await?;
        let answer: serde_json::Value = reply.json()?;
        let threads = answer["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let Some(thread) = threads
            .iter()
            .find(|t| t["comments"]["nodes"][0]["databaseId"].as_u64() == Some(root))
        else {
            return Ok(false);
        };
        if thread["isResolved"].as_bool() == Some(true) {
            return Ok(true);
        }
        let Some(id) = thread["id"].as_str() else {
            return Ok(false);
        };
        let mutation = serde_json::json!({
            "query": "mutation($id: ID!) { resolveReviewThread(input: {threadId: $id}) \
                      { thread { isResolved } } }",
            "variables": { "id": id },
        });
        let reply = self
            .http
            .send(Method::POST, self.url(&["graphql"], &[]), Some(&mutation))
            .await?;
        let answer: GraphqlDto = reply.json()?;
        match answer.errors.into_iter().next() {
            Some(first) => Err(ForgeError::Rejected {
                status: 422,
                message: first.message,
            }),
            None => Ok(true),
        }
    }

    async fn pull_approvals(&self, repo: &Repo, number: u64) -> Result<u32, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let reviews: Vec<serde_json::Value> = self
            .pages(&["repos", owner, name, "pulls", &number, "reviews"], &[])
            .await?;
        Ok(super::settings::approvals(&reviews, false))
    }

    async fn pull_facts(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<crate::approvals::PullFacts, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let num = number.to_string();
        let pr: serde_json::Value = self
            .get(&["repos", owner, name, "pulls", &num], &[])
            .await?;
        let head_sha = pr["head"]["sha"].as_str().unwrap_or_default().to_owned();
        let base_branch = pr["base"]["ref"].as_str().unwrap_or_default().to_owned();
        let mut authors = Vec::new();
        if let Some(u) = pr["user"]["login"].as_str()
            && !u.is_empty()
        {
            authors.push(u.to_owned());
        }
        // An unreadable commit list must not leave `exclude_authors` open: the error stops the
        // evaluation, and the dispatcher holds the merge until the facts can be read.
        let commits: Vec<serde_json::Value> = self
            .pages(&["repos", owner, name, "pulls", &num, "commits"], &[])
            .await?;
        for c in commits {
            if let Some(u) = c["author"]["login"].as_str()
                && !u.is_empty()
                && !authors.iter().any(|a| a.eq_ignore_ascii_case(u))
            {
                authors.push(u.to_owned());
            }
        }
        let raw_files: Vec<serde_json::Value> = self
            .pages(&["repos", owner, name, "pulls", &num, "files"], &[])
            .await?;
        let mut files = Vec::with_capacity(raw_files.len());
        // Unreadable trees stop the evaluation instead of hashing unknown modes: a different
        // fingerprint for the same head would expire its approvals.
        let head_modes = self.tree_modes(owner, name, &head_sha).await?;
        let base_modes = match pr["base"]["sha"].as_str() {
            Some(sha) => self.tree_modes(owner, name, sha).await?,
            None => Default::default(),
        };
        let mut patches = Vec::with_capacity(raw_files.len());
        for f in &raw_files {
            let Some(path) = f["filename"].as_str() else {
                continue;
            };
            let old_path = f["previous_filename"]
                .as_str()
                .filter(|s| !s.is_empty() && *s != path)
                .map(str::to_owned);
            files.push(crate::approvals::FileChange {
                path: path.to_owned(),
                old_path: old_path.clone(),
                added: f["additions"].as_u64().unwrap_or(0),
                removed: f["deletions"].as_u64().unwrap_or(0),
            });
            let status = f["status"].as_str().unwrap_or_default();
            let before = if status == "added" {
                Some("000000")
            } else {
                base_modes
                    .get(old_path.as_deref().unwrap_or(path))
                    .map(String::as_str)
            };
            let after = if status == "removed" {
                Some("000000")
            } else {
                head_modes.get(path).map(String::as_str)
            };
            patches.push(crate::approvals::PatchEntry {
                path: path.to_owned(),
                old_path,
                status: status.to_owned(),
                modes: before.zip(after).map(|(a, b)| (a.to_owned(), b.to_owned())),
                patch: f["patch"].as_str().map(str::to_owned),
                blob_sha: f["sha"].as_str().map(str::to_owned),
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
        let (owner, name) = split_repo(repo)?;
        let num = number.to_string();
        let reviews: Vec<serde_json::Value> = self
            .pages(&["repos", owner, name, "pulls", &num, "reviews"], &[])
            .await?;
        Ok(super::review::approved_reviews(&reviews))
    }

    async fn team_members(&self, _repo: &Repo, team: &str) -> Result<Vec<String>, ForgeError> {
        let Some((org, slug)) = team.trim().trim_start_matches('@').split_once('/') else {
            return Ok(Vec::new());
        };
        let members: Vec<serde_json::Value> = match self
            .pages(&["orgs", org, "teams", slug, "members"], &[])
            .await
        {
            Ok(list) => list,
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        Ok(members
            .iter()
            .filter_map(|u| u["login"].as_str().map(str::to_owned))
            .collect())
    }

    /// Counts via the issues list (core quota, 5000/h) instead of the search API (30/min, which a
    /// dashboard of several repos x labels would exhaust). The list has no total, so pages are
    /// walked and pulls (which the endpoint also returns) are dropped.
    async fn label_counts(
        &self,
        repo: &Repo,
        labels: &[String],
    ) -> Result<Vec<LabelCount>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let mut counts = Vec::with_capacity(labels.len());
        for label in labels {
            let query = [("state", "open".to_owned()), ("labels", label.clone())];
            let items: Vec<IssueDto> = self
                .pages(&["repos", owner, name, "issues"], &query)
                .await?;
            let open = items.iter().filter(|i| i.pull_request.is_none()).count();
            let filter = format!("is:issue is:open label:\"{label}\"");
            counts.push(LabelCount {
                label: label.clone(),
                open: u32::try_from(open).unwrap_or(u32::MAX),
                url: web_url(&repo.html_url, &["issues"], &[("q", &filter)]),
            });
        }
        Ok(counts)
    }

    async fn open_pulls(&self, repo: &Repo) -> Result<Vec<PullStatus>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let mut details = Vec::new();
        if let Some(numbers) = super::open_items::pull_numbers(self.http.auth_id(), repo) {
            for number in numbers {
                let d: DetailedPull = self
                    .get(&["repos", owner, name, "pulls", &number.to_string()], &[])
                    .await?;
                details.push((d.pull, d.detail));
            }
        } else {
            let dtos: Vec<PullDto> = self
                .pages(
                    &["repos", owner, name, "pulls"],
                    &[("state", "open".to_owned())],
                )
                .await?;
            for d in dtos {
                let detail = self
                    .get(&["repos", owner, name, "pulls", &d.number.to_string()], &[])
                    .await?;
                details.push((d, detail));
            }
        }
        let mut pulls = Vec::with_capacity(details.len());
        for (d, detail) in details {
            let sha = d.head.sha.as_str();
            let (statuses, status_list) = match self
                .get::<CombinedStatusDto>(&["repos", owner, name, "commits", sha, "status"], &[])
                .await
            {
                Ok(s) => (
                    commit_status(
                        s.state.as_deref().unwrap_or_default(),
                        s.total_count.unwrap_or(0),
                    ),
                    s.statuses,
                ),
                Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => {
                    (ChecksState::None, Vec::new())
                }
                Err(err) => return Err(err),
            };
            // Fine-grained tokens without "Checks: read" get 403: the statuses still count.
            let (runs, run_list) = match self
                .get::<CheckRunsDto>(
                    &["repos", owner, name, "commits", sha, "check-runs"],
                    &[("per_page", PAGE_LIMIT.to_string())],
                )
                .await
            {
                Ok(r) => (
                    r.check_runs.iter().fold(ChecksState::None, |acc, run| {
                        worst(
                            acc,
                            github_check_run(&run.status, run.conclusion.as_deref()),
                        )
                    }),
                    r.check_runs,
                ),
                Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => {
                    (ChecksState::None, Vec::new())
                }
                Err(err) => return Err(err),
            };
            pulls.push(PullStatus {
                number: d.number,
                title: d.title,
                linked_issues: closing_refs(d.body.as_deref().unwrap_or_default()),
                html_url: d.html_url,
                checks: worst(statuses, runs),
                failed_checks: failed_checks(&status_list, &run_list, &repo.html_url),
                mergeable: github_mergeable(detail.mergeable, detail.mergeable_state.as_deref()),
                updated_at: d.updated_at,
                author_gone: d
                    .user
                    .as_ref()
                    .is_some_and(|u| deleted_account(u.id, &u.login)),
                author: d.user.map(|u| u.login).unwrap_or_default(),
                by_orchestrator: false,
                outside_care: false,
                orphan: None,
                body: crate::model::body_excerpt(d.body.as_deref().unwrap_or_default()),
                labels: d.labels.into_iter().flatten().map(|l| l.name).collect(),
                draft: d.draft.unwrap_or(false),
                fork: is_fork(
                    d.head.repo.as_ref().map(|r| r.id),
                    d.base.as_ref().and_then(|b| b.repo.as_ref()).map(|r| r.id),
                ),
                head_branch: d.head.branch,
            });
        }
        Ok(pulls)
    }
}

impl GithubAdapter {
    /// Page `page` of the closed issues and pulls, most recently updated first; `counted` asks
    /// the search API for the whole history's count on a first page.
    async fn closed_listing(
        &self,
        repo: &Repo,
        page: u32,
        counted: bool,
    ) -> Result<crate::model::IssuePage, ForgeError> {
        let (owner, name) = split_repo(repo)?;

        // The issues endpoint returns pulls too; `pull_request` tells them apart.
        let query = [
            ("state", "closed".to_owned()),
            ("sort", "updated".to_owned()),
            ("direction", "desc".to_owned()),
            ("page", page.max(1).to_string()),
            ("per_page", PAGE_LIMIT.to_string()),
        ];
        let reply = self
            .http
            .send(
                Method::GET,
                self.url(&["repos", owner, name, "issues"], &query),
                None,
            )
            .await?;
        let next = reply.link_has_next();
        let dtos = reply.json::<Vec<IssueDto>>()?;
        // Without a Link header a full page may have a successor.
        let more = next.unwrap_or(dtos.len() >= PAGE_LIMIT);
        // The list has no total; the search API counts them, once per first page and only when
        // there is more than this page. Its stricter limit or an error leaves the count open.
        let total = if !counted {
            None
        } else if !more && page <= 1 {
            Some(dtos.len() as u64)
        } else if page <= 1 {
            // The search wants issues and pulls asked for apart.
            let mut sum = Some(0);
            for kind in ["issue", "pr"] {
                let count = self
                    .get::<SearchCountDto>(
                        &["search", "issues"],
                        &[
                            ("q", format!("repo:{owner}/{name} is:{kind} is:closed")),
                            ("per_page", "1".to_owned()),
                        ],
                    )
                    .await
                    .ok()
                    .map(|c| c.total_count);
                sum = sum.zip(count).map(|(a, b)| a + b);
            }
            sum
        } else {
            None
        };
        Ok(crate::model::IssuePage {
            items: dtos.into_iter().map(|d| closed_from(repo, d)).collect(),
            more,
            total,
        })
    }

    const fn branches(&self) -> super::branches::BranchAdmin<'_> {
        super::branches::BranchAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::GitHub,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_statuses_and_check_runs_are_listed() {
        let statuses: CombinedStatusDto = serde_json::from_str(
            r#"{"state":"failure","total_count":2,"statuses":[
                {"context":"ci/lint","state":"success","description":null,"target_url":null},
                {"context":"ci/test","state":"failure","description":"3 tests failed","target_url":"https://ci.example.org/b/4"}
            ]}"#,
        )
        .expect("statuses parse");
        let runs: CheckRunsDto = serde_json::from_str(
            r#"{"total_count":3,"check_runs":[
                {"name":"build","status":"completed","conclusion":"success"},
                {"name":"e2e","status":"completed","conclusion":"timed_out",
                 "details_url":"https://github.com/o/r/actions/runs/1/job/2",
                 "html_url":"https://github.com/o/r/runs/2","output":{"title":"Timed out","summary":""}},
                {"name":"docs","status":"completed","conclusion":"failure","html_url":"https://github.com/o/r/runs/3","output":{"title":null}}
            ]}"#,
        )
        .expect("check runs parse");
        let failed = failed_checks(
            &statuses.statuses,
            &runs.check_runs,
            "https://github.com/o/r",
        );
        let names: Vec<&str> = failed.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["ci/test", "e2e", "docs"]);
        assert_eq!(failed[0].description.as_deref(), Some("3 tests failed"));
        assert_eq!(failed[0].url.as_deref(), Some("https://ci.example.org/b/4"));
        // The job page beats the check-run page; the latter is the fallback.
        assert_eq!(
            failed[1].url.as_deref(),
            Some("https://github.com/o/r/actions/runs/1/job/2")
        );
        assert_eq!(failed[1].description.as_deref(), Some("Timed out"));
        assert_eq!(
            failed[2].url.as_deref(),
            Some("https://github.com/o/r/runs/3")
        );
        assert_eq!(failed[2].description, None);
    }

    #[test]
    fn api_root_for_cloud_and_enterprise() {
        assert_eq!(api_root("https://github.com/"), "https://api.github.com");
        assert_eq!(api_root("https://api.github.com"), "https://api.github.com");
        assert_eq!(
            api_root("https://ghe.corp:8443"),
            "https://ghe.corp:8443/api/v3"
        );
        assert_eq!(
            api_root("https://ghe.corp/api/v3/"),
            "https://ghe.corp/api/v3"
        );
    }

    #[test]
    fn classic_scopes_are_checked() {
        assert!(missing_from_header("repo, read:user").is_empty());
        assert!(missing_from_header("public_repo, user").is_empty());
        // Tokens that still carry the old notification scope keep working.
        assert!(missing_from_header("repo, notifications, read:user").is_empty());
        assert_eq!(missing_from_header(""), vec!["repo", "read:user"]);
        assert_eq!(missing_from_header("read:user"), vec!["repo"]);
    }
}

#[derive(Deserialize)]
struct PermissionDto {
    permission: String,
}
