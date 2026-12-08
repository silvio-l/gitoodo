//! Agent dashboard: open-issue counts per repo and status label, plus the open pull requests
//! with their check and merge state.

use super::questions::{QuestionEntry, RepoTurn};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{IssueKind, IssueQuery, LabelCount, PullStatus, Repo};
use crate::stale::{StaleConfig, is_stale, last_movement};
use crate::status::{IssueStatus, StatusInputs, StatusMapping, resolve_status};
use crate::store::views::{DashboardConfig, RepoScope, ViewConfig, ViewType};
use serde::Serialize;
use time::OffsetDateTime;

/// One dashboard row: a repo and its count per configured status label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoCounts {
    pub full_name: String,
    /// In the order of [`DashboardConfig::labels`].
    pub counts: Vec<LabelCount>,
    /// Open pull requests, ascending by number; empty when the repo has none or the token may
    /// not read them.
    pub pulls: Vec<PullStatus>,
    /// Open issues with their single status, ascending by number; empty when the repo's issues
    /// cannot be read.
    pub issues: Vec<IssueRow>,
}

/// One open issue of the dashboard with its status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IssueRow {
    pub number: u64,
    pub title: String,
    /// `html_url` exactly as the API returned it; see `forge::url::rewrite_origin`.
    pub html_url: String,
    pub status: IssueStatus,
    /// Nothing moved on the issue for longer than the repo's stale threshold.
    pub stale: bool,
    /// Newest movement: the issue itself or a linked open pull request.
    #[serde(with = "time::serde::rfc3339")]
    pub last_movement: OffsetDateTime,
    /// Logins the issue is assigned to; feeds the "assigned to me" filter (#195).
    pub assignees: Vec<String>,
    /// Label names as the forge returned them; the repo page searches and shows them.
    pub labels: Vec<String>,
    /// Start of the description ([`crate::model::body_excerpt`]) for the repo page's search.
    pub body: String,
}

/// What the status of each issue is derived from besides the issue itself.
#[derive(Debug, Clone, Copy)]
pub struct StatusSetup<'a> {
    /// The account's label mapping.
    pub mapping: &'a StatusMapping,
    /// Open questions to the user; their issues are `needs_user` unless a label decides.
    pub questions: &'a [QuestionEntry],
    /// Stale threshold settings.
    pub stale: &'a StaleConfig,
    /// The moment staleness is measured against.
    pub now: OffsetDateTime,
}

/// Counts open issues per status label for every repo of `repos` (all belonging to account
/// `account_id`) that the dashboard covers. Repos outside the view's account list or repo
/// selection are skipped without any request. Counting goes through
/// [`ForgeAdapter::label_counts`], so the adapter's page-count fallback applies.
///
/// # Errors
/// The first [`ForgeError`] of a count request.
pub async fn dashboard_counts(
    adapter: &dyn ForgeAdapter,
    account_id: &str,
    config: &DashboardConfig,
    repos: &[Repo],
    status: StatusSetup<'_>,
) -> Result<Vec<RepoCounts>, ForgeError> {
    dashboard_counts_each(adapter, account_id, config, repos, status, &|_, _, _| {}).await
}

/// [`dashboard_counts`] that reports every repo as it starts and once it is through (#940): its
/// full name, the [`RepoTurn`] and its row (`None` when it has none: skipped by the config, no
/// issue tracker, or failed), so a caller can show each repo as it arrives instead of waiting
/// for all.
///
/// # Errors
/// As [`dashboard_counts`].
pub async fn dashboard_counts_each(
    adapter: &dyn ForgeAdapter,
    account_id: &str,
    config: &DashboardConfig,
    repos: &[Repo],
    status: StatusSetup<'_>,
    on_repo: &(dyn Fn(&str, RepoTurn, Option<&RepoCounts>) + Send + Sync),
) -> Result<Vec<RepoCounts>, ForgeError> {
    let account_selected =
        config.accounts.is_empty() || config.accounts.iter().any(|a| a == account_id);
    let mut rows = Vec::new();
    if !account_selected || config.labels.is_empty() {
        return Ok(rows);
    }
    // One repo that cannot be counted never hides the others (docs/robustness.md); only when
    // every repo fails is the account's fetch an error.
    let mut isolation = crate::isolation::RepoIsolation::new("sync.repo_error");
    for repo in repos {
        if !config.repos.covers(account_id, &repo.full_name) {
            on_repo(&repo.full_name, RepoTurn::Done, None);
            continue;
        }
        on_repo(&repo.full_name, RepoTurn::Start, None);
        let row = repo_row(adapter, account_id, config, repo, status).await;
        match isolation.check(&repo.full_name, row) {
            Some(Some(row)) => {
                on_repo(&repo.full_name, RepoTurn::Done, Some(&row));
                rows.push(row);
            }
            Some(None) => on_repo(&repo.full_name, RepoTurn::Done, None),
            None => on_repo(&repo.full_name, RepoTurn::Failed, None),
        }
    }
    isolation.finish(rows)
}

/// The row of `repo`; `None` for a repo without issue tracker (mirror, disabled issues).
async fn repo_row(
    adapter: &dyn ForgeAdapter,
    account_id: &str,
    config: &DashboardConfig,
    repo: &Repo,
    status: StatusSetup<'_>,
) -> Result<Option<RepoCounts>, ForgeError> {
    {
        let counts = match adapter.label_counts(repo, &config.labels).await {
            Ok(counts) => counts,
            // Repo without issue tracker (mirror, disabled issues): no row, not a failed poll.
            Err(ForgeError::NotFound) => return Ok(None),
            Err(err) => return Err(err),
        };
        let query = IssueQuery {
            kind: Some(IssueKind::Issue),
            ..IssueQuery::default()
        };
        let issues = match super::questions::open_matching(adapter, repo, &query).await {
            Ok(issues) => issues,
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Vec::new(),
            Err(err) => return Err(err),
        };
        let mut pulls = match adapter.open_pulls(repo).await {
            Ok(pulls) => pulls,
            // Pull requests disabled or not readable with this token: counts still show.
            Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Vec::new(),
            Err(err) => return Err(err),
        };
        pulls.sort_by_key(|p| p.number);
        let issues = issue_rows(issues, account_id, repo, &pulls, status);
        Ok(Some(RepoCounts {
            full_name: repo.full_name.clone(),
            counts,
            pulls,
            issues,
        }))
    }
}

fn issue_rows(
    mut issues: Vec<crate::model::Issue>,
    account_id: &str,
    repo: &Repo,
    pulls: &[PullStatus],
    status: StatusSetup<'_>,
) -> Vec<IssueRow> {
    issues.sort_by_key(|i| i.number);
    issues
        .into_iter()
        .filter(|i| i.open)
        .map(|issue| {
            let open_question = status
                .questions
                .iter()
                .any(|q| q.repo == repo.full_name && q.number == issue.number);
            let resolved = resolve_status(
                &issue,
                status.mapping,
                StatusInputs {
                    pulls,
                    open_question,
                },
            );
            let last = last_movement(&issue, pulls);
            let days = status.stale.days_for(account_id, &repo.full_name);
            IssueRow {
                number: issue.number,
                title: issue.title,
                html_url: issue.html_url,
                status: resolved,
                stale: is_stale(last, status.now, days),
                last_movement: last,
                assignees: issue.assignees,
                labels: issue.labels,
                body: crate::model::body_excerpt(&issue.body),
            }
        })
        .collect()
}

/// The dashboard the popover shows: the first configured agent dashboard view, otherwise the
/// default status labels over every repo.
#[must_use]
pub fn dashboard_config(views: &[ViewConfig]) -> DashboardConfig {
    dashboard_view(views).unwrap_or_else(|| DashboardConfig {
        repos: RepoScope::All,
        ..DashboardConfig::default()
    })
}

/// The settings of the agent dashboard view; `None` when there is no such view.
pub fn dashboard_view(views: &[ViewConfig]) -> Option<DashboardConfig> {
    views.iter().find_map(|v| match &v.config {
        ViewType::AgentDashboard(config) => Some(config.clone()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::views::default_views;

    #[test]
    fn without_dashboard_view_all_repos_with_default_labels() {
        let config = dashboard_config(&default_views());
        assert_eq!(config.repos, RepoScope::All);
        assert!(config.labels.iter().any(|l| l == "needs-human"));
    }

    #[test]
    fn configured_dashboard_view_wins() {
        let mut views = default_views();
        let mut view = views[0].clone();
        view.config = ViewType::AgentDashboard(DashboardConfig {
            labels: vec!["x".into()],
            ..DashboardConfig::default()
        });
        views.push(view);
        assert_eq!(dashboard_config(&views).labels, ["x"]);
    }
}
