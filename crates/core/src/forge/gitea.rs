//! Gitea / Forgejo adapter (`/api/v1`, `Authorization: token <PAT>`).

use async_trait::async_trait;
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use time::OffsetDateTime;

use super::ForgeAdapter;
use super::check_logs::{self, JobLog};
use super::error::ForgeError;
use super::http::{HttpClient, Page, RetryPolicy, Secret, collect_pages};
use super::pulls::{
    closing_refs, commit_status, failed_check, gitea_deleted as deleted_account, gitea_mergeable,
    is_fork, wip_title,
};
use super::url::web_url;
use crate::model::{
    CheckResult, ChecksState, Comment, FailedCheck, Issue, IssueEdit, IssueKind, IssueQuery,
    LabelCount, MergeMethod, MergeOptions, NewIssue, NewPull, PullState, PullStatus, Repo,
    RequiredChecks, User,
};
use crate::orchestration::trust::Permission;

/// Scope probes: scope name and a cheap read endpoint that needs it.
/// `write:issue` cannot be probed without writing, so it is not checked here.
const PROBES: [(&str, &[&str]); 3] = [
    ("read:user", &["user"]),
    ("read:repository", &["user", "repos"]),
    ("read:issue", &["repos", "issues", "search"]),
];

/// Write scopes beyond answering (#978), each with an endpoint that needs it. They cannot be
/// probed with a read: the forge derives the access level from the method. [`write_probe`] sends
/// an empty body there, which the forge refuses in validation after its scope check, so nothing
/// is ever created.
pub(super) const WRITE_PROBES: [(&str, &[&str]); 2] = [
    // Pushing, merging, labels on pull requests, the CI file.
    ("write:repository", &["repos", "migrate"]),
    // Creating and deleting repositories of organisations.
    ("write:organization", &["orgs"]),
];

/// Whether the token holds the scope behind `url` (one of [`WRITE_PROBES`]): `Some(false)` when
/// the forge refuses for a named missing scope, `Some(true)` when the request got past the scope
/// check (the forge then rejects the empty body), `None` when the answer says neither (an older
/// forge without the endpoint, a refusal for another reason). One attempt, never repeated.
///
/// # Errors
/// `Unauthorized` for a rejected token; transport failures.
pub(super) async fn write_probe(
    http: &HttpClient,
    url: url::Url,
) -> Result<Option<bool>, ForgeError> {
    let empty = serde_json::json!({});
    let (status, reply) = http
        .send_unchecked(Method::POST, url, Some(&empty), &[])
        .await?;
    Ok(
        match super::http::classify_status(status, &reply.headers, &reply.text()) {
            Some(ForgeError::Forbidden {
                missing_scope: Some(_),
            }) => Some(false),
            Some(ForgeError::Rejected { .. }) | None => Some(true),
            Some(ForgeError::Unauthorized) => return Err(ForgeError::Unauthorized),
            Some(_) => None,
        },
    )
}

#[derive(Debug, Clone)]
pub struct GiteaAdapter {
    http: HttpClient,
}

impl GiteaAdapter {
    fn releases(&self) -> super::release::ReleaseApi<'_> {
        super::release::ReleaseApi {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
        };
        let listed = if extra.is_empty() {
            self.all_issues(repo, &api).await?
        } else {
            api.list_with(repo, "issues", extra).await?
        };
        listed
            .into_iter()
            .filter(|raw| raw["pull_request"].is_null())
            .map(|raw| {
                let dto: IssueDto = serde_json::from_value(raw.clone())
                    .map_err(|_| ForgeError::Decode("invalid issue payload".into()))?;
                super::maintenance::managed(
                    issue_from(repo, dto),
                    &raw,
                    crate::model::ForgeKind::Gitea,
                )
            })
            .collect()
    }

    /// Every issue of `repo`, open and closed. Inside a classifier poll only the issues updated
    /// since the last read come from the forge, the rest from the kept listing
    /// ([`super::issue_listing`], #1456).
    async fn all_issues(
        &self,
        repo: &Repo,
        api: &super::maintenance::Maintenance<'_>,
    ) -> Result<Vec<serde_json::Value>, ForgeError> {
        if !super::read_cache::active() {
            return api.list_with(repo, "issues", &[]).await;
        }
        let key = format!("{} {}", self.http.auth_id(), repo.html_url);
        // The count first: its time is where the next poll's read starts.
        let (total, read_at) = api.issue_total(repo).await?;
        let base = super::issue_listing::since(&key, read_at);
        if let Some((base, since)) = base.and_then(|b| Some((b, super::issue_listing::query(b)?))) {
            let changed = api.list_with(repo, "issues", &[("since", since)]).await?;
            if let Some(all) = super::issue_listing::update(&key, &changed, total, (base, read_at))
            {
                return Ok(all);
            }
        }
        let all = api.list_with(repo, "issues", &[]).await?;
        super::issue_listing::keep(&key, &all, total, read_at);
        Ok(all)
    }

    /// `base_url` is the server origin as entered by the user (sub-path installs allowed).
    ///
    /// # Errors
    /// `InvalidBaseUrl` or `Unauthorized` (token not sendable as a header).
    pub fn new(base_url: &str, token: &str) -> Result<Self, ForgeError> {
        let auth = Secret::new(format!("token {token}"));
        Ok(Self {
            http: HttpClient::new(base_url, "Authorization", auth)?,
        })
    }

    /// Repeat transient failures according to `retry` (see [`RetryPolicy`]).
    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.http = self.http.with_retry(retry);
        self
    }

    /// Ids of the named labels (repo labels first, then the owner organisation's). A name that
    /// exists nowhere is a refusal: Gitea does not create labels on the fly.
    async fn resolve_labels(
        &self,
        owner: &str,
        name: &str,
        wanted: &[String],
    ) -> Result<Vec<u64>, ForgeError> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let mut known: Vec<LabelIdDto> = self.pages(&["repos", owner, name, "labels"], &[]).await?;
        match self
            .pages::<LabelIdDto>(&["orgs", owner, "labels"], &[])
            .await
        {
            Ok(org) => known.extend(org),
            // A user-owned repo has no organisation labels.
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => {}
            Err(err) => return Err(err),
        }
        wanted
            .iter()
            .map(|w| {
                known
                    .iter()
                    .find(|l| &l.name == w)
                    .map(|l| l.id)
                    .ok_or_else(|| ForgeError::Rejected {
                        status: 422,
                        message: format!("label '{w}' does not exist in {owner}/{name}"),
                    })
            })
            .collect()
    }

    fn url(&self, segments: &[&str], query: &[(&str, String)]) -> url::Url {
        let mut all = vec!["api", "v1"];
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
                q.push(("limit", super::http::PAGE_LIMIT.to_string()));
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
                    // Forgejo answers `null` for some empty lists (the files of a pull request
                    // whose head is in its base, #2593): no items, not a broken reply.
                    items: reply.json::<Option<Vec<T>>>()?.unwrap_or_default(),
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

    /// Repo and org labels with their ids, best effort: the ids only refine the cell links of
    /// the dashboard, so a failed lookup must not fail the counts.
    async fn label_ids(&self, owner: &str, name: &str) -> Vec<LabelIdDto> {
        let limit = [("limit", "50".to_owned())];
        let mut all: Vec<LabelIdDto> = self
            .get(&["repos", owner, name, "labels"], &limit)
            .await
            .unwrap_or_default();
        let org: Vec<LabelIdDto> = self
            .get(&["orgs", owner, "labels"], &limit)
            .await
            .unwrap_or_default();
        all.extend(org);
        all
    }
}

#[derive(Deserialize)]
struct LabelIdDto {
    id: u64,
    name: String,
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
    full_name: Option<String>,
    avatar_url: Option<String>,
}

#[derive(Deserialize)]
struct OwnerDto {
    login: String,
    /// `-1` for the placeholder of a deleted account ([`deleted_account`]).
    #[serde(default)]
    id: Option<i64>,
}

#[derive(Deserialize)]
struct RepoDto {
    full_name: String,
    id: u64,
    html_url: String,
    owner: OwnerDto,
    /// KiB.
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

/// One issue of `GET …/issues/{n}/dependencies`: an issue that blocks `n`, in this or another
/// repository.
#[derive(Deserialize)]
struct BlockerDto {
    number: u64,
    repository: Option<BlockerRepoDto>,
}

#[derive(Deserialize)]
struct BlockerRepoDto {
    full_name: String,
}

#[derive(Deserialize)]
struct PullDto {
    number: u64,
    title: String,
    body: Option<String>,
    #[serde(default)]
    labels: Option<Vec<LabelDto>>,
    html_url: String,
    mergeable: Option<bool>,
    head: HeadDto,
    /// The target branch; only its repository is read (#2376).
    #[serde(default)]
    base: Option<PullBaseRepoDto>,
    /// Missing before Gitea 1.22; the title prefix tells a draft there ([`wip_title`]).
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
    /// The repository the branch lives in; 0 or missing for a deleted fork.
    #[serde(default)]
    repo_id: Option<u64>,
}

#[derive(Deserialize)]
struct PullBaseRepoDto {
    #[serde(default)]
    repo_id: Option<u64>,
}

/// Forgejo sends `"statuses": null` for a commit without any status; `#[serde(default)]` only
/// covers a missing field, so an explicit null must map to an empty list as well.
fn null_as_empty<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Deserialize)]
struct CombinedStatusDto {
    state: Option<String>,
    total_count: Option<u64>,
    #[serde(default, deserialize_with = "null_as_empty")]
    statuses: Vec<StatusDto>,
}

#[derive(Deserialize)]
struct StatusDto {
    context: String,
    status: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    target_url: Option<String>,
}

/// Open/closed/merged state of a pull.
#[derive(Deserialize)]
struct PullStateDto {
    state: String,
    #[serde(default)]
    merged: bool,
}

/// The parts of a pull needed to find its head commit and the protected base branch.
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

/// The merge switches of a repo; an older Forgejo/Gitea without a switch means "not offered".
#[derive(Deserialize)]
struct RepoMergeDto {
    #[serde(default)]
    allow_merge_commits: bool,
    #[serde(default)]
    allow_squash_merge: bool,
    #[serde(default)]
    allow_rebase: bool,
    #[serde(default)]
    allow_fast_forward_only_merge: bool,
}

#[derive(Deserialize)]
struct PullBaseDto {
    base: BaseDto,
    merge_base: Option<String>,
}

/// The jobs of one Actions run (#1568).
#[derive(Deserialize)]
struct ActionJobsDto {
    #[serde(default)]
    jobs: Vec<ActionJobDto>,
}

#[derive(Deserialize)]
struct ActionJobDto {
    id: u64,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct BranchDto {
    commit: BranchCommitDto,
}

#[derive(Deserialize)]
struct BranchCommitDto {
    id: String,
}

const fn merge_style(method: MergeMethod) -> &'static str {
    match method {
        MergeMethod::Merge => "merge",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
        MergeMethod::FastForward => "fast-forward-only",
    }
}

#[derive(Deserialize)]
struct NumberDto {
    number: u64,
}

#[derive(Deserialize)]
struct ProtectionDto {
    /// Forgejo and current Gitea send both `rule_name` and the older `branch_name` (a serde
    /// alias would reject that as a duplicate field); old servers send only `branch_name`.
    #[serde(default)]
    rule_name: Option<String>,
    #[serde(default)]
    branch_name: Option<String>,
    #[serde(default)]
    enable_status_check: bool,
    #[serde(default, deserialize_with = "null_as_empty")]
    status_check_contexts: Vec<String>,
    /// Order of glob rules (Gitea 1.23+, Forgejo); absent on older servers.
    #[serde(default)]
    priority: Option<i64>,
}

impl ProtectionDto {
    fn name(&self) -> &str {
        self.rule_name
            .as_deref()
            .or(self.branch_name.as_deref())
            .unwrap_or_default()
    }
}

/// The protection rule that applies to `branch`, as Gitea/Forgejo pick it: a rule named exactly
/// like the branch wins, else the first glob rule (`release/*`, `**`) that matches, ordered by
/// `priority` where the server reports it and by list order otherwise.
fn protection_for<'a>(rules: &'a [ProtectionDto], branch: &str) -> Option<&'a ProtectionDto> {
    if let Some(exact) = rules
        .iter()
        .find(|r| !super::glob::is_pattern(r.name()) && r.name() == branch)
    {
        return Some(exact);
    }
    let mut globs: Vec<&ProtectionDto> = rules
        .iter()
        .filter(|r| super::glob::is_pattern(r.name()))
        .collect();
    globs.sort_by_key(|r| r.priority.unwrap_or(i64::MAX));
    globs
        .into_iter()
        .find(|r| super::glob::matches(r.name(), branch, Some('/')))
}

impl From<UserDto> for User {
    fn from(u: UserDto) -> Self {
        Self {
            login: u.login,
            display_name: non_empty(u.full_name),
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
    let merged = d.pull_request.as_ref().is_some_and(|p| {
        p.get("merged").and_then(serde_json::Value::as_bool) == Some(true)
            || p.get("merged_at").is_some_and(|v| !v.is_null())
    });
    let closed_at = d.closed_at;
    crate::model::ClosedIssue {
        issue: issue_from(repo, d),
        closed_at,
        merged,
        // The API records no close reason.
        reason: None,
    }
}

fn issue_from(repo: &Repo, d: IssueDto) -> Issue {
    let author = d.user.map(|u| u.login).unwrap_or_default();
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
        author,
        // The list payload does not say who commented last; the sync layer derives it
        // from `list_comments` when it needs it.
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
    match query.kind {
        Some(IssueKind::Issue) => q.push(("type", "issues".into())),
        Some(IssueKind::Pull) => q.push(("type", "pulls".into())),
        None => {}
    }
    if !query.labels.is_empty() {
        q.push(("labels", query.labels.join(",")));
    }
    if let Some(assignee) = &query.assignee {
        q.push(("assigned_by", assignee.clone()));
    }
    q
}

#[async_trait]
impl ForgeAdapter for GiteaAdapter {
    async fn is_forgejo(&self) -> Result<bool, ForgeError> {
        super::runner_api::detect_forgejo(&self.http).await
    }

    async fn recent_threads(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::loops::ThreadHead>, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
        let filter = super::release::milestone_filter(crate::model::ForgeKind::Gitea, milestone);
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
        }
        .current_name(full_name)
        .await
    }

    async fn ci_runners(&self, repo: &Repo) -> Result<super::settings::CiRunners, ForgeError> {
        super::settings::RepoAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
        }
        .ci_runners(repo)
        .await
    }

    async fn repo_settings(
        &self,
        repo: &Repo,
    ) -> Result<super::settings::RepoSettings, ForgeError> {
        super::settings::RepoAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
        }
        .rules(repo, branch)
        .await
    }

    async fn create_repo(&self, new: &super::setup::NewRepo) -> Result<Repo, ForgeError> {
        super::setup::RepoSetup {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
        }
        .put_label(repo, existing, label)
        .await
    }

    async fn label_usage(&self, repo: &Repo, label: &str) -> Result<u64, ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
        }
        .delete_label(repo, label)
        .await
    }

    async fn close_milestone(&self, repo: &Repo, id: u64) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
        }
        .close_milestone(repo, id)
        .await
    }

    async fn create_milestone(&self, repo: &Repo, title: &str) -> Result<(), ForgeError> {
        super::maintenance::Maintenance {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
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
            kind: crate::model::ForgeKind::Gitea,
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
            .pages(&["repos", owner, name, "issues", &number, "timeline"], &[])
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
            .get(&["repos", owner, name, "git", "commits", sha], &[])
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
        let mut missing = Vec::new();
        for (scope, path) in PROBES {
            let query = [("limit", "1".to_owned())];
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

    async fn missing_extra_scopes(&self) -> Result<Vec<String>, ForgeError> {
        let mut missing = Vec::new();
        for (scope, path) in WRITE_PROBES {
            if write_probe(&self.http, self.url(path, &[])).await? == Some(false) {
                missing.push(scope.to_owned());
            }
        }
        Ok(missing)
    }

    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        let dtos: Vec<RepoDto> = self.pages(&["user", "repos"], &[]).await?;
        Ok(dtos.into_iter().map(Repo::from).collect())
    }

    async fn list_issues(&self, repo: &Repo, query: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let dtos: Vec<IssueDto> = self
            .pages(&["repos", owner, name, "issues"], &issue_filter(query))
            .await?;
        Ok(dtos
            .into_iter()
            .map(|d| issue_from(repo, d))
            .filter(|i| {
                query
                    .assignee
                    .as_ref()
                    .is_none_or(|a| i.assignees.iter().any(|x| x.eq_ignore_ascii_case(a)))
            })
            .collect())
    }

    async fn open_items(&self, repo: &Repo) -> Result<Vec<Issue>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let key = format!("{} {}", self.http.auth_id(), repo.html_url);
        let path = ["repos", owner, name, "issues"];
        // Issues and pulls together: without `type` the endpoint lists both.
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
        let (owner, name) = split_repo(repo)?;
        // Forgejo sorts by the last update on request (closest to the close); servers that do
        // not know the parameter list the newest first.
        let query = [
            ("state", "closed".to_owned()),
            ("sort", "recentupdate".to_owned()),
            ("page", page.max(1).to_string()),
            ("limit", super::http::PAGE_LIMIT.to_string()),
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
        let total = reply.header_u64("x-total-count");
        let dtos = reply.json::<Vec<IssueDto>>()?;
        // Without a Link header a full page may have a successor.
        let more = next.unwrap_or(dtos.len() >= super::http::PAGE_LIMIT);
        Ok(crate::model::IssuePage {
            items: dtos.into_iter().map(|d| closed_from(repo, d)).collect(),
            more,
            total,
        })
    }

    // Gitea serves pulls through the issues endpoints, so `kind` needs no routing here.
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
        // One request: Forgejo and Gitea list every comment of an issue at once and ignore
        // `page` and `limit` there, so paging read the same 50 or more comments up to the page
        // limit again and again (#1456).
        let dtos: Vec<CommentDto> = self
            .get(&["repos", owner, name, "issues", &number, "comments"], &[])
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
        // A repository with dependencies switched off answers 404.
        match self
            .pages::<BlockerDto>(
                &["repos", owner, name, "issues", &number, "dependencies"],
                &[],
            )
            .await
        {
            Ok(dtos) => Ok(dtos
                .into_iter()
                .map(|d| {
                    let repo_name = d
                        .repository
                        .map_or_else(|| repo.full_name.clone(), |r| r.full_name);
                    (repo_name, d.number)
                })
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
        let (blocker_owner, blocker_name) = blocker
            .0
            .split_once('/')
            .ok_or_else(|| ForgeError::Decode("blocker without owner".into()))?;
        let number = number.to_string();
        let url = self.url(
            &["repos", owner, name, "issues", &number, "dependencies"],
            &[],
        );
        let payload = serde_json::json!({
            "owner": blocker_owner,
            "repo": blocker_name,
            "index": blocker.1,
        });
        self.http.send(Method::DELETE, url, Some(&payload)).await?;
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
        let (owner, name) = split_repo(repo)?;
        let ids = self.resolve_labels(owner, name, labels).await?;
        if ids.is_empty() {
            return Ok(());
        }
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "issues", &number, "labels"], &[]);
        let payload = serde_json::json!({ "labels": ids });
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
        let ids = match self.resolve_labels(owner, name, &[label.to_owned()]).await {
            Ok(ids) => ids,
            // Unknown label: it cannot be set on the issue either.
            Err(ForgeError::Rejected { .. }) => return Ok(()),
            Err(err) => return Err(err),
        };
        let number = number.to_string();
        let id = ids[0].to_string();
        let url = self.url(
            &["repos", owner, name, "issues", &number, "labels", &id],
            &[],
        );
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

    async fn create_issue(&self, repo: &Repo, new: &NewIssue) -> Result<Issue, ForgeError> {
        super::once::issue(self, self.http.auth_id(), repo, new, async {
            let (owner, name) = split_repo(repo)?;
            let labels = self.resolve_labels(owner, name, &new.labels).await?;
            let url = self.url(&["repos", owner, name, "issues"], &[]);
            let payload = serde_json::json!({
                "title": new.title,
                "body": new.body,
                "labels": labels,
                "assignees": new.assignees,
            });
            let reply = self.http.send(Method::POST, url, Some(&payload)).await?;
            Ok(issue_from(repo, reply.json::<IssueDto>()?))
        })
        .await
    }

    fn attachment_support(&self) -> super::attachments::AttachmentSupport {
        super::attachments::AttachmentSupport::OnIssue
    }

    async fn upload_attachment(
        &self,
        repo: &Repo,
        number: Option<u64>,
        file: &super::http::MultipartFile<'_>,
    ) -> Result<super::attachments::Attached, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number
            .ok_or_else(|| ForgeError::Decode("an issue file needs its issue".into()))?
            .to_string();
        let url = self.url(
            &["repos", owner, name, "issues", &number, "assets"],
            &[("name", file.name.to_owned())],
        );
        let reply = self.http.send_multipart(url, "attachment", file).await?;
        Ok(reply
            .json::<super::attachments::GiteaAssetDto>()?
            .attached())
    }

    async fn issue_attachments(
        &self,
        repo: &Repo,
        number: u64,
        _body: &str,
    ) -> Result<Vec<super::attachments::Attached>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let assets: Vec<super::attachments::GiteaAssetDto> = self
            .get(&["repos", owner, name, "issues", &number, "assets"], &[])
            .await?;
        Ok(assets
            .into_iter()
            .map(super::attachments::GiteaAssetDto::attached)
            .collect())
    }

    async fn download_attachment(
        &self,
        _repo: &Repo,
        file: &super::attachments::Attached,
        max: usize,
    ) -> Result<Vec<u8>, ForgeError> {
        if !file.link.contains("/attachments/") {
            return Err(ForgeError::InvalidBaseUrl);
        }
        let url = self
            .http
            .at_path(&file.link)
            .ok_or(ForgeError::InvalidBaseUrl)?;
        self.http.download(url, max).await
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
        let mut payload =
            serde_json::json!({ "Do": merge_style(method), "delete_branch_after_merge": true });
        if let Some(sha) = head_sha {
            payload["head_commit_id"] = sha.into();
        }
        self.http.send(Method::POST, url, Some(&payload)).await?;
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
            None,
        )))
    }

    async fn merge_options(&self, repo: &Repo) -> Result<MergeOptions, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let d: RepoMergeDto = self.get(&["repos", owner, name], &[]).await?;
        let allowed = [
            (d.allow_merge_commits, MergeMethod::Merge),
            (d.allow_squash_merge, MergeMethod::Squash),
            (d.allow_rebase, MergeMethod::Rebase),
            (d.allow_fast_forward_only_merge, MergeMethod::FastForward),
        ];
        Ok(MergeOptions {
            methods: allowed
                .into_iter()
                .filter_map(|(on, method)| on.then_some(method))
                .collect(),
            auto_merge: true,
            linear: false,
        })
    }

    async fn enable_auto_merge(
        &self,
        repo: &Repo,
        number: u64,
        method: MergeMethod,
    ) -> Result<(), ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let url = self.url(&["repos", owner, name, "pulls", &number, "merge"], &[]);
        let payload = serde_json::json!({
            "Do": merge_style(method),
            "merge_when_checks_succeed": true,
            "delete_branch_after_merge": true,
        });
        self.http.send(Method::POST, url, Some(&payload)).await?;
        Ok(())
    }

    async fn is_up_to_date(&self, repo: &Repo, number: u64) -> Result<bool, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let pull: PullBaseDto = self
            .get(&["repos", owner, name, "pulls", &number], &[])
            .await?;
        let branch: BranchDto = self
            .get(&["repos", owner, name, "branches", &pull.base.name], &[])
            .await?;
        Ok(pull.merge_base.is_some_and(|b| b == branch.commit.id))
    }

    /// The Actions API names the job of the run page when its jobs, ordered by id, put one at
    /// the page's index whose name the check carries; else the page's own log route is read
    /// (the run number of the page need not be the API's run id).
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
            let Some(link) = check.url.as_deref() else {
                continue;
            };
            let Some((run, index)) = check_logs::gitea_job(link, &repo.full_name) else {
                continue;
            };
            let run = run.to_string();
            let api = self
                .get::<ActionJobsDto>(
                    &["repos", owner, name, "actions", "runs", &run, "jobs"],
                    &[],
                )
                .await
                .ok()
                .and_then(|mut jobs| {
                    jobs.jobs.sort_by_key(|job| job.id);
                    jobs.jobs
                        .get(index)
                        .filter(|job| check_logs::names_job(&check.name, &job.name))
                        .map(|job| job.id.to_string())
                });
            let url = match api {
                Some(id) => self.url(&["repos", owner, name, "actions", "jobs", &id, "logs"], &[]),
                None => match url::Url::parse(&format!("{}/logs", link.trim_end_matches('/'))) {
                    Ok(url) => url,
                    Err(_) => continue,
                },
            };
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
        let statuses: Vec<StatusDto> = match self
            .get(
                &["repos", owner, name, "commits", sha, "statuses"],
                &[("limit", "50".to_owned())],
            )
            .await
        {
            Ok(s) => s,
            Err(ForgeError::NotFound) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        Ok(statuses
            .iter()
            .map(|s| CheckResult {
                name: s.context.clone(),
                state: commit_status(&s.status, 1),
            })
            .collect())
    }

    async fn commit_checks(&self, repo: &Repo, sha: &str) -> Result<Vec<CheckResult>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let status: CombinedStatusDto = match self
            .get(&["repos", owner, name, "commits", sha, "status"], &[])
            .await
        {
            Ok(s) => s,
            Err(ForgeError::NotFound) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        Ok(status
            .statuses
            .iter()
            .map(|s| CheckResult {
                name: s.context.clone(),
                state: commit_status(&s.status, 1),
            })
            .collect())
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
        // Reading the protection rules needs admin rights; without them, report every check.
        let rules: Vec<ProtectionDto> = match self
            .pages(&["repos", owner, name, "branch_protections"], &[])
            .await
        {
            Ok(rules) => rules,
            Err(ForgeError::Forbidden { .. } | ForgeError::NotFound) => {
                return Ok(RequiredChecks {
                    required_known: false,
                    checks: reported.clone(),
                    reported,
                });
            }
            Err(err) => return Err(err),
        };
        // The rule Gitea/Forgejo applies to the base branch: one named exactly like it, else the
        // first glob rule that matches it (by priority where the forge has one).
        let required: Vec<&String> = protection_for(&rules, &refs.base.name)
            .filter(|r| r.enable_status_check)
            .map(|r| r.status_check_contexts.iter().collect())
            .unwrap_or_default();
        // Required contexts may be globs too; each counts with the worst state it matched.
        let checks = required
            .into_iter()
            .map(|context| CheckResult {
                name: context.clone(),
                state: reported
                    .iter()
                    .filter(|c| &c.name == context || super::glob::matches(context, &c.name, None))
                    .map(|c| c.state)
                    .reduce(super::pulls::worst)
                    .unwrap_or(ChecksState::Pending),
            })
            .collect();
        Ok(RequiredChecks {
            required_known: true,
            checks,
            reported,
        })
    }

    /// Forgejo and Gitea have no API to answer or resolve a line thread: answers go on the
    /// conversation ([`ForgeAdapter::reply_review`]'s default) and nothing is resolved.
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
        let mut comments = Vec::new();
        for review in &reviews {
            let Some(id) = review["id"].as_u64() else {
                continue;
            };
            if review["comments_count"].as_u64() == Some(0) {
                continue;
            }
            let review_id = id.to_string();
            let list: Vec<serde_json::Value> = self
                .get(
                    &[
                        "repos", owner, name, "pulls", &num, "reviews", &review_id, "comments",
                    ],
                    &[],
                )
                .await?;
            comments.push((id, list));
        }
        let conversation = self.list_comments(repo, number, IssueKind::Pull).await?;
        Ok(super::review::from_gitea(
            &reviews,
            &comments,
            &conversation,
        ))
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
        if !status.target_url.is_empty() {
            payload["target_url"] = serde_json::Value::String(status.target_url.clone());
        }
        self.http.send(Method::POST, url, Some(&payload)).await?;
        Ok(())
    }

    /// One review with every note; a refused review (a line the forge does not take) is posted
    /// note by note, each as a review of its own.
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
        let url = self.url(&["repos", owner, name, "pulls", &num, "reviews"], &[]);
        let comment = |note: &super::review::LineNote| {
            serde_json::json!({
                "path": note.path,
                "body": note.body,
                "new_position": note.line,
                "old_position": 0,
            })
        };
        let payload = serde_json::json!({
            "commit_id": sha,
            "body": body,
            "event": "COMMENT",
            "comments": notes.iter().map(comment).collect::<Vec<_>>(),
        });
        match self
            .http
            .send(Method::POST, url.clone(), Some(&payload))
            .await
        {
            Ok(_) => return Ok(vec![true; notes.len()]),
            Err(ForgeError::Rejected { .. }) if notes.len() > 1 => {}
            Err(ForgeError::Rejected { .. }) => return Ok(vec![false; notes.len()]),
            Err(err) => return Err(err),
        }
        let mut placed = Vec::with_capacity(notes.len());
        for note in notes {
            let one = serde_json::json!({
                "commit_id": sha,
                "body": "",
                "event": "COMMENT",
                "comments": [comment(note)],
            });
            placed.push(
                match self.http.send(Method::POST, url.clone(), Some(&one)).await {
                    Ok(_) => true,
                    Err(ForgeError::Rejected { .. }) => false,
                    Err(err) => return Err(err),
                },
            );
        }
        Ok(placed)
    }

    async fn pull_approvals(&self, repo: &Repo, number: u64) -> Result<u32, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let number = number.to_string();
        let reviews: Vec<serde_json::Value> = self
            .pages(&["repos", owner, name, "pulls", &number, "reviews"], &[])
            .await?;
        Ok(super::settings::approvals(&reviews, true))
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
        let files: Vec<crate::approvals::FileChange> = raw_files
            .iter()
            .filter_map(|f| {
                let path = f["filename"].as_str()?.to_owned();
                let old_path = f["previous_filename"]
                    .as_str()
                    .filter(|s| !s.is_empty() && *s != path)
                    .map(str::to_owned);
                Some(crate::approvals::FileChange {
                    path,
                    old_path,
                    added: f["additions"].as_u64().unwrap_or(0),
                    removed: f["deletions"].as_u64().unwrap_or(0),
                })
            })
            .collect();
        let diff_seg = format!("{num}.diff");
        let diff_url = self.url(&["repos", owner, name, "pulls", &diff_seg], &[]);
        // No fallback fingerprint from `/files`: it would differ from the diff-based one of the
        // same head and expire approvals over a passing network error; the error holds instead.
        let diff = self.http.send(Method::GET, diff_url, None).await?.text();
        let fingerprint = if diff.lines().any(|line| line.starts_with("Binary files ")) {
            crate::pr_review::diff::fingerprint(&format!("{diff}\nBinary files at {head_sha}"))
        } else {
            crate::pr_review::diff::fingerprint(&diff)
        };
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
        let search: serde_json::Value = match self
            .get(&["orgs", org, "teams", "search"], &[("q", slug.to_owned())])
            .await
        {
            Ok(v) => v,
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        let team_id = search["data"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| {
                t["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(slug))
            })
            .and_then(|t| t["id"].as_u64());
        let Some(id) = team_id else {
            return Ok(Vec::new());
        };
        let id = id.to_string();
        let members: Vec<serde_json::Value> =
            match self.pages(&["teams", &id, "members"], &[]).await {
                Ok(list) => list,
                Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => return Ok(Vec::new()),
                Err(err) => return Err(err),
            };
        Ok(members
            .iter()
            .filter_map(|u| u["login"].as_str().map(str::to_owned))
            .collect())
    }

    async fn label_counts(
        &self,
        repo: &Repo,
        labels: &[String],
    ) -> Result<Vec<LabelCount>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let label_ids = self.label_ids(owner, name).await;
        let mut counts = Vec::with_capacity(labels.len());
        for label in labels {
            // limit=1: only the X-Total-Count header matters, not the items.
            let query = [
                ("state", "open".to_owned()),
                ("type", "issues".to_owned()),
                ("labels", label.clone()),
                ("limit", "1".to_owned()),
            ];
            let url = self.url(&["repos", owner, name, "issues"], &query);
            let reply = self.http.send(Method::GET, url, None).await?;
            let open = match reply.header_u64("x-total-count") {
                Some(total) => total,
                // Header missing (proxy or older version): count by paging instead.
                None => {
                    let q = [
                        ("state", "open".to_owned()),
                        ("type", "issues".to_owned()),
                        ("labels", label.clone()),
                    ];
                    let all: Vec<IssueDto> =
                        self.pages(&["repos", owner, name, "issues"], &q).await?;
                    all.len() as u64
                }
            };
            // The web list filters by label id only; without one it opens the plain issue list.
            let url = match label_ids.iter().find(|l| &l.name == label) {
                Some(l) => web_url(
                    &repo.html_url,
                    &["issues"],
                    &[("state", "open"), ("labels", &l.id.to_string())],
                ),
                None => web_url(&repo.html_url, &["issues"], &[("state", "open")]),
            };
            counts.push(LabelCount {
                label: label.clone(),
                open: u32::try_from(open).unwrap_or(u32::MAX),
                url,
            });
        }
        Ok(counts)
    }

    async fn open_pulls(&self, repo: &Repo) -> Result<Vec<PullStatus>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let dtos: Vec<PullDto> =
            if let Some(numbers) = super::open_items::pull_numbers(self.http.auth_id(), repo) {
                let mut pulls = Vec::with_capacity(numbers.len());
                for number in numbers {
                    pulls.push(
                        self.get(&["repos", owner, name, "pulls", &number.to_string()], &[])
                            .await?,
                    );
                }
                pulls
            } else {
                self.pages(
                    &["repos", owner, name, "pulls"],
                    &[("state", "open".to_owned())],
                )
                .await?
            };
        // The head commits' statuses a few at once (#1456): one request each, and a repository
        // with many open pull requests otherwise waits for them one after the other.
        let statuses: Vec<Result<CombinedStatusDto, ForgeError>> = {
            use futures_util::StreamExt;
            let heads: Vec<String> = dtos.iter().map(|d| d.head.sha.clone()).collect();
            futures_util::stream::iter(heads)
                .map(|sha: String| async move {
                    self.get::<CombinedStatusDto>(
                        &["repos", owner, name, "commits", &sha, "status"],
                        &[],
                    )
                    .await
                })
                .buffered(PARALLEL_STATUSES)
                .collect()
                .await
        };
        let mut pulls = Vec::with_capacity(dtos.len());
        for (d, status) in dtos.into_iter().zip(statuses) {
            let (checks, failed_checks) = match status {
                Ok(s) => (
                    commit_status(
                        s.state.as_deref().unwrap_or_default(),
                        s.total_count.unwrap_or(0),
                    ),
                    failed_statuses(&s.statuses, &repo.html_url),
                ),
                Err(ForgeError::NotFound) => (ChecksState::None, Vec::new()),
                Err(err) => return Err(err),
            };
            pulls.push(PullStatus {
                number: d.number,
                linked_issues: closing_refs(d.body.as_deref().unwrap_or_default()),
                html_url: d.html_url,
                checks,
                failed_checks,
                mergeable: gitea_mergeable(d.mergeable),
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
                draft: d.draft.unwrap_or(false) || wip_title(&d.title),
                fork: is_fork(d.head.repo_id, d.base.and_then(|b| b.repo_id)),
                title: d.title,
                head_branch: d.head.branch,
            });
        }
        Ok(pulls)
    }
}

/// Head commit statuses [`GiteaAdapter::open_pulls`] reads at once.
const PARALLEL_STATUSES: usize = 4;

/// The failed contexts of a combined status (one entry per context, the newest), in its order.
fn failed_statuses(statuses: &[StatusDto], repo_url: &str) -> Vec<FailedCheck> {
    statuses
        .iter()
        .filter(|s| commit_status(&s.status, 1) == ChecksState::Failure)
        .map(|s| {
            failed_check(
                &s.context,
                s.description.as_deref(),
                s.target_url.as_deref(),
                repo_url,
            )
        })
        .collect()
}

impl GiteaAdapter {
    const fn branches(&self) -> super::branches::BranchAdmin<'_> {
        super::branches::BranchAdmin {
            http: &self.http,
            kind: crate::model::ForgeKind::Gitea,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CombinedStatusDto, ProtectionDto, failed_statuses};

    /// #1456: the comments of an issue are one request, also with 50 or more, which Forgejo
    /// lists at once whatever page is asked for.
    #[tokio::test]
    async fn the_comments_of_an_issue_are_one_request() {
        use crate::forge::ForgeAdapter;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let comments: Vec<serde_json::Value> = (1..=51)
            .map(|id| {
                serde_json::json!({
                    "id": id, "body": format!("c{id}"), "user": {"login": "u"},
                    "created_at": "2026-11-23T10:00:00Z"
                })
            })
            .collect();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/issues/7/comments"))
            .respond_with(ResponseTemplate::new(200).set_body_json(comments))
            .expect(1)
            .mount(&server)
            .await;
        let adapter = super::GiteaAdapter::new(&server.uri(), "t").unwrap();
        let repo = crate::model::Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: format!("{}/o/r", server.uri()),
        };
        let read = adapter
            .list_comments(&repo, 7, crate::model::IssueKind::Issue)
            .await
            .unwrap();
        assert_eq!(read.len(), 51);
    }

    /// #1456: inside a poll, the second read of the issue listing asks only for what changed
    /// since the first and the count of all issues; a count that no longer fits (a deleted issue)
    /// reads the whole listing again. Outside a poll every read is whole.
    #[tokio::test]
    async fn a_later_poll_reads_only_the_changed_issues() {
        use crate::forge::ForgeAdapter;
        use wiremock::matchers::{method, path, query_param, query_param_is_missing};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let issue = |n: u64, updated: &str, title: &str| {
            serde_json::json!({
                "number": n, "title": title, "body": "", "state": "open",
                "updated_at": updated, "created_at": "2026-11-01T00:00:00Z",
                "html_url": format!("http://x/o/r/issues/{n}"), "comments": 0
            })
        };
        let server = MockServer::start().await;
        let listing = "/api/v1/repos/o/r/issues";
        let whole = Mock::given(method("GET"))
            .and(path(listing))
            .and(query_param("limit", "50"))
            .and(query_param_is_missing("since"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                issue(2, "2026-11-23T10:00:00Z", "two"),
                issue(1, "2026-11-23T09:00:00Z", "one"),
            ])))
            .expect(2)
            .mount_as_scoped(&server)
            .await;
        let changed = Mock::given(method("GET"))
            .and(path(listing))
            .and(query_param("since", "2026-11-23T09:59:00Z"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                issue(3, "2026-11-23T11:00:00Z", "three"),
                issue(1, "2026-11-23T10:30:00Z", "one, edited"),
            ])))
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        let total = |count: &str, date: &str| {
            Mock::given(method("GET"))
                .and(path(listing))
                .and(query_param("limit", "1"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("x-total-count", count)
                        .insert_header("date", date),
                )
        };
        let adapter = super::GiteaAdapter::new(&server.uri(), "t").unwrap();
        let repo = crate::model::Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: format!("{}/o/r", server.uri()),
        };
        let titles = |issues: Vec<crate::forge::maintenance::ManagedIssue>| {
            issues
                .into_iter()
                .map(|m| m.issue.title)
                .collect::<Vec<_>>()
        };
        let read = || crate::forge::read_cache::scoped(adapter.managed_issues(&repo));
        {
            let _count = total("2", "Mon, 23 Nov 2026 10:00:00 GMT")
                .mount_as_scoped(&server)
                .await;
            assert_eq!(titles(read().await.unwrap()), ["two", "one"]);
        }
        {
            let _count = total("3", "Mon, 23 Nov 2026 11:00:00 GMT")
                .mount_as_scoped(&server)
                .await;
            assert_eq!(
                titles(read().await.unwrap()),
                ["three", "two", "one, edited"]
            );
        }
        drop(changed);
        // The next read starts a minute before the last one; issue 2 was deleted since.
        let _none = Mock::given(method("GET"))
            .and(path(listing))
            .and(query_param("since", "2026-11-23T10:59:00Z"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        let _count = total("2", "Mon, 23 Nov 2026 12:00:00 GMT")
            .mount_as_scoped(&server)
            .await;
        assert_eq!(titles(read().await.unwrap()), ["two", "one"], "read whole");
        drop(whole);
        super::super::issue_listing::forget(&format!(
            "{} {}",
            adapter.http.auth_id(),
            repo.html_url
        ));
    }

    #[test]
    fn combined_status_lists_the_failed_contexts() {
        // Shape of a Forgejo reply: Actions links are paths, external CI links are absolute.
        let raw = r#"{"state":"failure","total_count":3,"statuses":[
            {"context":"ci/build","status":"success","description":"ok","target_url":"/o/r/actions/runs/1/jobs/0"},
            {"context":"ci/test","status":"failure","description":"Failing after 2m","target_url":"/o/r/actions/runs/1/jobs/1"},
            {"context":"woodpecker","status":"error","description":"","target_url":"https://ci.example.org/o/r/9"}
        ]}"#;
        let dto: CombinedStatusDto = serde_json::from_str(raw).expect("status parses");
        let failed = failed_statuses(&dto.statuses, "https://git.example.org/o/r");
        assert_eq!(failed.len(), 2);
        assert_eq!(failed[0].name, "ci/test");
        assert_eq!(failed[0].description.as_deref(), Some("Failing after 2m"));
        assert_eq!(
            failed[0].url.as_deref(),
            Some("https://git.example.org/o/r/actions/runs/1/jobs/1")
        );
        assert_eq!(failed[1].name, "woodpecker");
        assert_eq!(failed[1].description, None);
        assert_eq!(
            failed[1].url.as_deref(),
            Some("https://ci.example.org/o/r/9")
        );
    }

    #[test]
    fn status_without_description_or_link_parses() {
        let raw = r#"{"state":"failure","total_count":1,"statuses":[{"context":"lint","status":"failure"}]}"#;
        let dto: CombinedStatusDto = serde_json::from_str(raw).expect("status parses");
        let failed = failed_statuses(&dto.statuses, "https://git.example.org/o/r");
        assert_eq!(failed[0].name, "lint");
        assert_eq!(failed[0].url, None);
    }

    #[test]
    fn combined_status_without_any_status_is_empty() {
        // Exact Forgejo reply for a commit that never got a status.
        let raw = r#"{"state":"","sha":"","total_count":0,"statuses":null,"repository":null,"commit_url":"","url":""}"#;
        let dto: CombinedStatusDto = serde_json::from_str(raw).expect("null statuses must parse");
        assert!(dto.statuses.is_empty());
        assert_eq!(dto.total_count, Some(0));
    }

    #[test]
    fn protection_with_null_contexts_is_empty() {
        let raw = r#"{"rule_name":"dev","enable_status_check":false,"status_check_contexts":null}"#;
        let dto: ProtectionDto = serde_json::from_str(raw).expect("null contexts must parse");
        assert!(dto.status_check_contexts.is_empty());
    }

    #[test]
    fn protection_with_rule_and_branch_name_parses() {
        // Forgejo sends both names (shortened reply of Forgejo 17).
        let raw = r#"[{"branch_name":"dev","rule_name":"dev","enable_status_check":true,"status_check_contexts":["gate/nas"]}]"#;
        let rules: Vec<ProtectionDto> = serde_json::from_str(raw).expect("both names must parse");
        assert_eq!(rules[0].name(), "dev");
        let old: ProtectionDto =
            serde_json::from_str(r#"{"branch_name":"main"}"#).expect("old servers");
        assert_eq!(old.name(), "main");
        assert!(super::protection_for(&rules, "dev").is_some());
    }
}

#[derive(Deserialize)]
struct PermissionDto {
    permission: String,
}
