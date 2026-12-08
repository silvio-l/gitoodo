//! One poll of one account: builds the [`Snapshot`] that feeds diff, notifications and tray.

use super::Snapshot;
use super::dashboard::{
    IssueRow, RepoCounts, StatusSetup, dashboard_config, dashboard_counts_each,
};
use super::questions::{QuestionEntry, RepoTurn, SnapshotError, question_snapshot_each};
use super::state::FetchError;
use crate::forge::{ForgeAdapter, read_cache, url::rewrite_origin};
use crate::model::{FailedCheck, Issue, LabelCount, PullStatus, Repo};
use crate::stale::StaleConfig;
use crate::status::StatusMapping;
use crate::store::views::{ViewConfig, ViewType};
use time::OffsetDateTime;

/// Result of one successful poll.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountFetch {
    /// Counted for the tray and used for the "new question" diff: the entries of the views that
    /// count in the tray.
    pub snapshot: Snapshot,
    /// Full entries for the webview, over all "waiting for me" views of the account.
    pub entries: Vec<QuestionEntry>,
    /// Keys ([`super::question_key`]) of the entries found only by views whose tray counter is
    /// off (#1376): listed and counted in the window, left out of tray, Dock and notifications.
    pub quiet: Vec<String>,
    /// Dashboard rows with rewritten cell URLs; `None` when the dashboard was not due.
    pub dashboard: Option<Vec<RepoCounts>>,
    /// Full names of the account's enabled repos, sorted case-insensitively.
    pub repos: Vec<String>,
    /// Full names of every repo the forge listed for the account, switched off or not, sorted as
    /// `repos`: every poll lists them, so a repo created or removed on the forge shows up with
    /// the next poll (see [`super::repo_list`]).
    pub listed: Vec<String>,
}

impl From<SnapshotError> for FetchError {
    fn from(err: SnapshotError) -> Self {
        match err {
            SnapshotError::RateLimited(retry_after) => Self::RateLimited { retry_after },
            SnapshotError::InvalidToken => Self::TokenRejected,
            SnapshotError::MissingScope(scope) => Self::MissingScope(scope),
            SnapshotError::Unreachable => Self::Unreachable,
            SnapshotError::Tls => Self::Tls,
            SnapshotError::Other(text) => Self::Failed(text),
        }
    }
}

/// Which per-repo pass of a poll reads a repo (#940): the window names it while it waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadPass {
    /// A "waiting for me" view: the questions and tasks for the user.
    Questions,
    /// The dashboard: issues and pull requests.
    Issues,
}

/// What a poll reports while it runs (#940), so the window can show each repo as it arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchStep {
    /// The account's enabled repos, sorted as [`AccountFetch::repos`].
    Listed(Vec<String>),
    /// A pass starts reading one repo; the next step of the account ends it.
    Reading { name: String, pass: ReadPass },
    /// One repo is through. `row` is its dashboard row (URLs rewritten as in the result) when
    /// this poll reads the dashboard and the repo has one; `failed` when a pass could not read
    /// it this round (the poll goes on with the others).
    Repo {
        name: String,
        row: Option<RepoCounts>,
        failed: bool,
    },
}

/// Receiver of [`FetchStep`]s; called on the polling task, so it must not block.
pub type FetchProgress<'a> = &'a (dyn Fn(FetchStep) + Send + Sync);

/// Per-poll settings of [`fetch_account`].
pub struct FetchOptions<'a> {
    /// Full names of this account's switched-off repos.
    pub disabled: &'a [&'a str],
    pub status_mapping: &'a StatusMapping,
    pub stale: &'a StaleConfig,
    /// Whether the dashboard counts are fetched too.
    pub with_dashboard: bool,
    /// Logins of the separate orchestrator accounts of this forge host (#709, #764,
    /// [`crate::orchestration::acting::orchestrator_logins`]); empty while the orchestrator
    /// writes with the user's own account.
    pub orchestrator: &'a [String],
    /// The label names and the dispatcher's branch prefix that tell a person's pull request
    /// outside Gitoodo's care ([`crate::care_order::outside`], `PullStatus::outside_care`);
    /// `None` marks none (no orchestration set up).
    pub care: Option<(&'a crate::orchestration::config::Profile, &'a str)>,
    /// What the dispatcher did with orphaned pull requests ([`crate::care_order::orphan`],
    /// `PullStatus::orphan`); `None` marks none.
    pub orphans: Option<&'a crate::care_order::orphan::Book>,
    /// Who this account's questions are for and its repository rules (#1511); `None` reads every
    /// card as it names its person.
    pub asking: Option<&'a crate::addressee::Asking>,
    /// Told about the listing and each repo as it is through (#940); `None` when nobody asks.
    /// A repo counts as through after the last pass that reads it: the dashboard when it is
    /// due, otherwise the last "waiting for me" view.
    pub progress: Option<FetchProgress<'a>>,
}

/// Polls every "waiting for me" view and merges their entries without duplicates; entries only
/// the views without `counts_in_tray` find are named in [`AccountFetch::quiet`] (#1376), so the
/// switch hides the tray counter, never the view. Also and, when `with_dashboard`, the dashboard counts (see [`dashboard_config`]). Repos named in `disabled`
/// (full names of this account's switched-off repos) are skipped.
///
/// The poll runs as one read scope ([`read_cache::scoped`], #1695): a listing read by several
/// views costs one request, replies with an `ETag` are asked again with `If-None-Match`, and the
/// open issues and pulls of a repository are only read whole on the first poll, later only what
/// changed since ([`ForgeAdapter::open_items`]).
///
/// # Errors
/// [`FetchError`] for the first failing request; the text contains no secrets.
pub async fn fetch_account(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    account_id: &str,
    views: &[ViewConfig],
    options: FetchOptions<'_>,
) -> Result<AccountFetch, FetchError> {
    read_cache::scoped(poll_account(adapter, base_url, account_id, views, options)).await
}

async fn poll_account(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    account_id: &str,
    views: &[ViewConfig],
    options: FetchOptions<'_>,
) -> Result<AccountFetch, FetchError> {
    let FetchOptions {
        disabled,
        status_mapping,
        stale,
        with_dashboard,
        orchestrator,
        care,
        orphans,
        asking,
        progress,
    } = options;
    let report = |step: FetchStep| {
        if let Some(progress) = progress {
            progress(step);
        }
    };
    // Repos a pass could not read: they are through as failed after the last pass.
    let failed = std::sync::Mutex::new(std::collections::HashSet::<String>::new());
    let note_failed = |name: &str, turn: RepoTurn| -> bool {
        let mut failed = failed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if turn == RepoTurn::Failed {
            failed.insert(name.to_owned());
        }
        failed.contains(name)
    };
    let filters = waiting_filters(views);
    let mut entries: Vec<QuestionEntry> = Vec::new();
    let mut quiet: Vec<String> = Vec::new();
    let mut dashboard = None;
    let mut phases = Phases::start();
    // Listed on every poll, also without a counting view: one paginated request keeps the repo
    // list of the account current (new repos appear, removed ones go).
    let all = match adapter.list_repos().await {
        Ok(repos) => repos,
        Err(err) => return Err(SnapshotError::from_forge(err, adapter).await.into()),
    };
    let listed = repo_names_of(&all);
    let repos = enabled_repos(all, disabled);
    let repo_names = repo_names_of(&repos);
    report(FetchStep::Listed(repo_names.clone()));
    phases.listed(repos.len());
    if !filters.is_empty() || with_dashboard {
        let last = filters.len().checked_sub(1);
        for (index, filter) in filters.into_iter().enumerate() {
            let final_pass = !with_dashboard && Some(index) == last;
            let on_repo = |name: &str, turn: RepoTurn| {
                if turn == RepoTurn::Start {
                    report(FetchStep::Reading {
                        name: name.to_owned(),
                        pass: ReadPass::Questions,
                    });
                    return;
                }
                let failed = note_failed(name, turn);
                if final_pass {
                    report(FetchStep::Repo {
                        name: name.to_owned(),
                        row: None,
                        failed,
                    });
                }
            };
            let found = question_snapshot_each(
                adapter, base_url, account_id, filter, &repos, asking, &on_repo,
            )
            .await?;
            for entry in found {
                let key = super::question_key(&entry);
                if push_unique(&mut entries, entry) && !filter.counts_in_tray {
                    quiet.push(key);
                }
            }
        }
        phases.questions_read();
        if with_dashboard {
            let config = dashboard_config(views);
            let status = StatusSetup {
                mapping: status_mapping,
                questions: &entries,
                stale,
                now: time::OffsetDateTime::now_utc(),
            };
            let on_row = |name: &str, turn: RepoTurn, row: Option<&RepoCounts>| {
                if turn == RepoTurn::Start {
                    report(FetchStep::Reading {
                        name: name.to_owned(),
                        pass: ReadPass::Issues,
                    });
                    return;
                }
                report(FetchStep::Repo {
                    name: name.to_owned(),
                    row: row.map(|r| {
                        mark_orchestrated(
                            rewrite_row(r.clone(), base_url),
                            orchestrator,
                            care,
                            orphans.map(|book| (account_id, book)),
                        )
                    }),
                    failed: note_failed(name, turn),
                });
            };
            let rows =
                match dashboard_counts_each(adapter, account_id, &config, &repos, status, &on_row)
                    .await
                {
                    Ok(rows) => rows,
                    Err(err) => return Err(SnapshotError::from_forge(err, adapter).await.into()),
                };
            dashboard = Some(
                rows.into_iter()
                    .map(|r| {
                        mark_orchestrated(
                            rewrite_row(r, base_url),
                            orchestrator,
                            care,
                            orphans.map(|book| (account_id, book)),
                        )
                    })
                    .collect(),
            );
            phases.dashboard_read();
        }
    }
    phases.log(account_id);
    entries.retain(|e| !waits_on_orchestrator(e, orchestrator));
    quiet.retain(|key| entries.iter().any(|e| super::question_key(e) == *key));
    Ok(AccountFetch {
        snapshot: Snapshot {
            questions: entries
                .iter()
                .filter(|e| !quiet.contains(&super::question_key(e)))
                .map(to_issue)
                .collect(),
        },
        entries,
        quiet,
        dashboard,
        repos: repo_names,
        listed,
    })
}

/// How long the parts of one account fetch took (`sync_phases`, docs/logging.md): the repo
/// listing, the "waiting for me" pass and, when due, the dashboard pass.
struct Phases {
    began: std::time::Instant,
    mark: std::time::Instant,
    repos: usize,
    list_ms: u128,
    questions_ms: u128,
    dashboard_ms: Option<u128>,
}

impl Phases {
    fn start() -> Self {
        let now = std::time::Instant::now();
        Self {
            began: now,
            mark: now,
            repos: 0,
            list_ms: 0,
            questions_ms: 0,
            dashboard_ms: None,
        }
    }

    fn lap(&mut self) -> u128 {
        let now = std::time::Instant::now();
        let took = now.duration_since(self.mark).as_millis();
        self.mark = now;
        took
    }

    fn listed(&mut self, repos: usize) {
        self.repos = repos;
        self.list_ms = self.lap();
    }

    fn questions_read(&mut self) {
        self.questions_ms = self.lap();
    }

    fn dashboard_read(&mut self) {
        self.dashboard_ms = Some(self.lap());
    }

    fn log(&self, account_id: &str) {
        tracing::debug!(
            event = "sync_phases",
            component = "sync",
            account = account_id,
            repos = self.repos,
            list_ms = self.list_ms,
            questions_ms = self.questions_ms,
            dashboard_ms = self.dashboard_ms,
            total_ms = self.began.elapsed().as_millis(),
            "account fetch phases"
        );
    }
}

/// Every "waiting for me" filter, what [`fetch_account`] polls: the ones that count in the tray
/// first, so an item both kinds find counts in the tray (#1376).
fn waiting_filters(views: &[ViewConfig]) -> Vec<&crate::store::views::IssueFilterConfig> {
    let mut filters: Vec<_> = views
        .iter()
        .filter_map(|v| match &v.config {
            ViewType::WaitingForMe(f) => Some(f),
            ViewType::AgentDashboard(_) => None,
        })
        .collect();
    filters.sort_by_key(|f| !f.counts_in_tray);
    filters
}

/// Reads one issue of the account again (#939), as [`fetch_account`] would see it: the dispatcher
/// just reported a question there, and the list should show it before the next poll. `repo` is
/// `owner/name`.
///
/// # Errors
/// [`FetchError`] for the first failing request (also when the repo is not visible to the
/// token); the text contains no secrets.
pub async fn fetch_issue(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    account_id: &str,
    views: &[ViewConfig],
    repo: &str,
    number: u64,
    (orchestrator, asking): (&[String], Option<&crate::addressee::Asking>),
) -> Result<super::questions::IssueRead, FetchError> {
    let repo = crate::answer::find_repo(adapter, repo).await?;
    let filters = waiting_filters(views);
    Ok(super::questions::read_issue(
        adapter,
        base_url,
        account_id,
        &filters,
        &repo,
        number,
        (orchestrator, asking),
    )
    .await?)
}

/// Whether `login` is one of the separate orchestrator accounts in `orchestrator`.
fn orchestrator_login(login: &str, orchestrator: &[String]) -> bool {
    !login.is_empty() && orchestrator.iter().any(|o| o.eq_ignore_ascii_case(login))
}

/// Marks the pulls the orchestrator opened itself (#709): they never wait for the user. With
/// `care` (label names and branch prefix) also a person's pull outside Gitoodo's care, with
/// `orphans` (account and the dispatcher's book) what Gitoodo did with an orphaned one.
fn mark_orchestrated(
    mut row: RepoCounts,
    orchestrator: &[String],
    care: Option<(&crate::orchestration::config::Profile, &str)>,
    orphans: Option<(&str, &crate::care_order::orphan::Book)>,
) -> RepoCounts {
    for pull in &mut row.pulls {
        pull.orphan =
            orphans.and_then(|(account, book)| book.mark(account, &row.full_name, pull.number));
        pull.by_orchestrator = orchestrator_login(&pull.author, orchestrator);
        pull.outside_care = care.is_some_and(|(profile, branch_prefix)| {
            let own = crate::care_order::Own {
                branch_prefix,
                logins: orchestrator,
            };
            crate::care_order::outside(pull, profile, own)
        });
    }
    row
}

/// An item the orchestrator opened itself waits for the user only with an open question card
/// for them (#709); without one the orchestrator is still working on it.
pub(super) fn waits_on_orchestrator(entry: &QuestionEntry, orchestrator: &[String]) -> bool {
    orchestrator_login(&entry.author, orchestrator) && entry.blocks.is_empty()
}

/// Full names for the filter options, sorted case-insensitively.
fn repo_names_of(repos: &[Repo]) -> Vec<String> {
    super::repo_list::sorted_names(repos)
}

/// Drops the repos the user switched off.
fn enabled_repos(mut repos: Vec<Repo>, disabled: &[&str]) -> Vec<Repo> {
    repos.retain(|r| !disabled.contains(&r.full_name.as_str()));
    repos
}

/// Reported URLs point at the forge's own `ROOT_URL`; the user opens them via the account origin.
fn rewrite(url: String, base_url: &str) -> String {
    rewrite_origin(&url, base_url).unwrap_or(url)
}

/// A check link on the forge itself (Forgejo Actions) gets the account origin like the pull;
/// links to an external CI (`forge_url` has another origin) stay as reported.
fn rewrite_on_forge(url: String, forge_url: &str, base_url: &str) -> String {
    let origin = |u: &str| url::Url::parse(u).ok().map(|u| u.origin());
    match (origin(&url), origin(forge_url)) {
        (Some(a), Some(b)) if a == b => rewrite(url, base_url),
        _ => url,
    }
}

fn rewrite_row(row: RepoCounts, base_url: &str) -> RepoCounts {
    RepoCounts {
        counts: row
            .counts
            .into_iter()
            .map(|c| LabelCount {
                url: rewrite(c.url, base_url),
                ..c
            })
            .collect(),
        pulls: row
            .pulls
            .into_iter()
            .map(|p| PullStatus {
                failed_checks: p
                    .failed_checks
                    .into_iter()
                    .map(|c| FailedCheck {
                        url: c.url.map(|u| rewrite_on_forge(u, &p.html_url, base_url)),
                        ..c
                    })
                    .collect(),
                html_url: rewrite(p.html_url, base_url),
                ..p
            })
            .collect(),
        issues: row
            .issues
            .into_iter()
            .map(|i| IssueRow {
                html_url: rewrite(i.html_url, base_url),
                ..i
            })
            .collect(),
        ..row
    }
}

/// Adds `entry` unless an entry of the same item is there; `true` when it was added.
fn push_unique(entries: &mut Vec<QuestionEntry>, entry: QuestionEntry) -> bool {
    let fresh = !entries
        .iter()
        .any(|e| e.repo == entry.repo && e.number == entry.number);
    if fresh {
        entries.push(entry);
    }
    fresh
}

/// Minimal [`Issue`] carrying what diff and toasts use (id and title).
fn to_issue(entry: &QuestionEntry) -> Issue {
    Issue {
        repo: entry.repo.clone(),
        number: entry.number,
        kind: entry.kind,
        title: entry.title.clone(),
        body: String::new(),
        labels: Vec::new(),
        assignees: Vec::new(),
        author: entry.last_commenter.clone(),
        last_commenter: Some(entry.last_commenter.clone()),
        comments: 0,
        open: true,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        html_url: entry.url.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::ForgeError;
    use crate::model::{Comment, IssueKind, IssueQuery, User};
    use crate::store::{AccountSeen, NotificationType};
    use crate::sync::{Toast, ToastItem, diff, plan_toasts, question_id};
    use async_trait::async_trait;
    use std::collections::BTreeSet;
    use std::time::Duration;

    #[test]
    fn check_links_on_the_forge_follow_the_account_origin() {
        let base = "https://git.example.org";
        let pull = "http://forgejo:3000/o/r/pulls/4";
        assert_eq!(
            rewrite_on_forge("http://forgejo:3000/o/r/actions/runs/1".into(), pull, base),
            "https://git.example.org/o/r/actions/runs/1"
        );
        // An external CI keeps its own address.
        assert_eq!(
            rewrite_on_forge("https://ci.example.org/o/r/9".into(), pull, base),
            "https://ci.example.org/o/r/9"
        );
    }

    /// Forge with one repo whose open issues are fixed; the filters decide what matches.
    struct Fake(Vec<Issue>);

    #[async_trait]
    impl ForgeAdapter for Fake {
        async fn current_user(&self) -> Result<User, ForgeError> {
            Ok(User {
                login: "me".into(),
                display_name: None,
                avatar_url: None,
            })
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(vec![Repo {
                full_name: "o/r".into(),
                owner: "o".into(),
                size_kb: None,
                forge_id: 1,
                html_url: "http://x/o/r".into(),
            }])
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            Ok(self.0.clone())
        }
        async fn get_issue(&self, _: &Repo, n: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            self.0
                .iter()
                .find(|i| i.number == n)
                .cloned()
                .ok_or(ForgeError::NotFound)
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            Ok(Vec::new())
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
            Ok(Vec::new())
        }
    }

    fn issue(number: u64, labels: &[&str], assignee: bool) -> Issue {
        Issue {
            repo: "o/r".into(),
            number,
            kind: IssueKind::Issue,
            title: format!("Issue {number}"),
            body: String::new(),
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            assignees: if assignee {
                vec!["me".into()]
            } else {
                Vec::new()
            },
            author: "agent".into(),
            last_commenter: Some("agent".into()),
            comments: 1,
            open: true,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            html_url: "http://x/o/r".into(),
        }
    }

    fn view(id: &str, label: &str, counts_in_tray: bool) -> ViewConfig {
        ViewConfig {
            id: id.into(),
            name: id.into(),
            config: ViewType::WaitingForMe(crate::store::views::IssueFilterConfig {
                labels_include: vec![label.into()],
                assigned_to_me: true,
                counts_in_tray,
                ..Default::default()
            }),
        }
    }

    /// Toasts planned for what a second poll finds on top of an empty first poll.
    async fn toasts_for(issues: Vec<Issue>, views: &[ViewConfig]) -> Vec<Toast> {
        let fetched = fetch_account(
            &Fake(issues),
            "http://x",
            "a",
            views,
            FetchOptions {
                disabled: &[],
                status_mapping: &StatusMapping::default(),
                stale: &StaleConfig::default(),
                with_dashboard: false,
                orchestrator: &[],
                care: None,
                orphans: None,
                asking: None,
                progress: None,
            },
        )
        .await
        .unwrap();
        let new = diff(
            Some(&Snapshot::default()),
            &fetched.snapshot,
            &AccountSeen::default(),
        );
        plan_toasts("a", &new, &BTreeSet::from([NotificationType::Question]))
    }

    fn numbers(toasts: &[Toast]) -> Vec<u64> {
        toasts
            .iter()
            .map(|t| match t {
                Toast::Item {
                    item: ToastItem::Question { number, .. },
                    ..
                } => *number,
                Toast::Summary { .. } => panic!("unexpected summary"),
            })
            .collect()
    }

    #[tokio::test]
    async fn a_new_hit_of_a_counting_view_notifies() {
        let views = [view("ask", "an:mensch", true)];
        let toasts = toasts_for(vec![issue(1, &["an:mensch"], true)], &views).await;
        assert_eq!(numbers(&toasts), [1]);
    }

    #[tokio::test]
    async fn a_plain_new_issue_without_a_counting_view_never_notifies() {
        let views = [view("ask", "an:mensch", true)];
        let toasts = toasts_for(vec![issue(2, &[], true), issue(3, &[], false)], &views).await;
        assert!(toasts.is_empty());
    }

    #[tokio::test]
    async fn a_hit_in_a_view_that_does_not_count_never_notifies() {
        let views = [view("ask", "an:mensch", true), view("side", "extra", false)];
        let toasts = toasts_for(vec![issue(4, &["extra"], true)], &views).await;
        assert!(toasts.is_empty());
    }

    #[tokio::test]
    async fn an_item_in_two_counting_views_notifies_exactly_once() {
        let views = [view("ask", "an:mensch", true), view("also", "extra", true)];
        let toasts = toasts_for(vec![issue(5, &["an:mensch", "extra"], true)], &views).await;
        assert_eq!(numbers(&toasts), [5]);
    }

    /// #939: one issue read again is exactly what the full poll would list for it.
    #[tokio::test]
    async fn a_single_issue_reads_like_the_full_poll() {
        let views = [view("ask", "an:mensch", true), view("side", "extra", false)];
        let fake = Fake(vec![
            issue(1, &["an:mensch"], true),
            issue(2, &["extra"], true),
        ]);
        let read = |number| fetch_issue(&fake, "http://x", "a", &views, "o/r", number, (&[], None));
        let asked = read(1).await.unwrap();
        assert_eq!(asked.title, "Issue 1");
        assert_eq!(asked.entry.map(|e| e.number), Some(1));
        assert!(!asked.quiet);
        // A view that does not count in the tray still lists it (#1376), but quietly.
        let other = read(2).await.unwrap();
        assert_eq!(other.title, "Issue 2");
        assert_eq!(other.entry.map(|e| e.number), Some(2));
        assert!(other.quiet);
        let none = read(3).await;
        assert!(none.is_err() || none.is_ok_and(|r| r.entry.is_none() && !r.quiet));
        // An item the separate orchestrator account opened without a card stays out.
        let mine = fetch_issue(
            &fake,
            "http://x",
            "a",
            &views,
            "o/r",
            1,
            (&["agent".into()], None),
        )
        .await
        .unwrap();
        assert_eq!(mine.entry, None);
        assert!(read(9).await.is_err());
        assert!(
            fetch_issue(&fake, "http://x", "a", &views, "o/gone", 1, (&[], None))
                .await
                .is_err()
        );
    }

    /// Tray count of what one poll finds with `views`.
    async fn tray_count(issues: Vec<Issue>, views: &[ViewConfig]) -> u32 {
        let fetched = poll(issues, views).await;
        let quiet = fetched
            .entries
            .iter()
            .filter(|e| fetched.quiet.contains(&crate::sync::question_key(e)))
            .count();
        let counts = crate::sync::counts::account_counts(
            &fetched.entries,
            &crate::sync::counts::LocalAnswers::new(),
        )
        .with_quiet(quiet, 0);
        counts.tray_total(counts.total)
    }

    /// What one poll of `issues` finds with `views`.
    async fn poll(issues: Vec<Issue>, views: &[ViewConfig]) -> AccountFetch {
        fetch_account(
            &Fake(issues),
            "http://x",
            "a",
            views,
            FetchOptions {
                disabled: &[],
                status_mapping: &StatusMapping::default(),
                stale: &StaleConfig::default(),
                with_dashboard: false,
                orchestrator: &[],
                care: None,
                orphans: None,
                asking: None,
                progress: None,
            },
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn tray_counts_an_item_in_two_counting_views_once() {
        let views = [view("ask", "an:mensch", true), view("also", "extra", true)];
        let issues = vec![
            issue(5, &["an:mensch", "extra"], true),
            issue(6, &["extra"], true),
        ];
        assert_eq!(tray_count(issues, &views).await, 2);
    }

    #[tokio::test]
    async fn tray_ignores_views_that_do_not_count() {
        let views = [view("ask", "an:mensch", true), view("side", "extra", false)];
        let issues = vec![issue(5, &["an:mensch"], true), issue(6, &["extra"], true)];
        assert_eq!(tray_count(issues, &views).await, 1);
    }

    /// #1376: a view with the tray counter off is still polled: it lists and counts its items in
    /// the window, only the tray leaves them out.
    #[tokio::test]
    async fn a_view_without_the_tray_counter_is_still_polled() {
        let views = [view("ask", "an:mensch", false)];
        let issues = vec![
            issue(1, &["an:mensch"], true),
            issue(2, &["an:mensch"], true),
            issue(3, &["an:mensch"], true),
        ];
        let fetched = poll(issues.clone(), &views).await;
        let numbers: Vec<u64> = fetched.entries.iter().map(|e| e.number).collect();
        assert_eq!(numbers, [1, 2, 3]);
        assert_eq!(fetched.quiet, ["q:o/r#1", "q:o/r#2", "q:o/r#3"]);
        assert!(fetched.snapshot.questions.is_empty());
        let window = crate::sync::counts::account_counts(
            &fetched.entries,
            &crate::sync::counts::LocalAnswers::new(),
        );
        assert_eq!(window.total, 3);
        assert_eq!(tray_count(issues, &views).await, 0);
    }

    /// An item both a counting and a quiet view find counts in the tray.
    #[tokio::test]
    async fn an_item_a_counting_view_finds_is_never_quiet() {
        let views = [view("side", "extra", false), view("ask", "an:mensch", true)];
        let issues = vec![
            issue(5, &["an:mensch", "extra"], true),
            issue(6, &["extra"], true),
        ];
        let fetched = poll(issues.clone(), &views).await;
        assert_eq!(fetched.entries.len(), 2);
        assert_eq!(fetched.quiet, ["q:o/r#6"]);
        assert_eq!(tray_count(issues, &views).await, 1);
    }

    fn entry(repo: &str, number: u64) -> QuestionEntry {
        QuestionEntry {
            repo: repo.into(),
            number,
            title: "t".into(),
            author: "a".into(),
            url: "http://x".into(),
            last_commenter: "bot".into(),
            waiting_since: time::OffsetDateTime::UNIX_EPOCH,
            blocks: Vec::new(),
            kind: crate::model::IssueKind::Issue,
            body: String::new(),
            comments: Vec::new(),
            checklist: Vec::new(),
            history: Default::default(),
        }
    }

    #[test]
    fn items_of_the_orchestrator_account_do_not_wait_for_the_user() {
        let bots = ["alice-bot".to_owned()];
        // A pull the bot opened is flagged; the user's own and unknown authors are not.
        let pull = |number: u64, author: &str| PullStatus {
            head_branch: String::new(),
            body: String::new(),
            labels: Vec::new(),
            number,
            title: "p".into(),
            html_url: "http://x".into(),
            linked_issues: Vec::new(),
            checks: crate::model::ChecksState::Failure,
            failed_checks: Vec::new(),
            mergeable: crate::model::Mergeable::Unknown,
            updated_at: None,
            author: author.into(),
            by_orchestrator: false,
            author_gone: false,
            outside_care: false,
            orphan: None,
            draft: false,
            fork: false,
        };
        let row = RepoCounts {
            full_name: "a/b".into(),
            counts: Vec::new(),
            pulls: vec![pull(1, "Alice-Bot"), pull(2, "alice"), pull(3, "")],
            issues: Vec::new(),
        };
        let flags: Vec<bool> = mark_orchestrated(row.clone(), &bots, None, None)
            .pulls
            .iter()
            .map(|p| p.by_orchestrator)
            .collect();
        assert_eq!(flags, [true, false, false]);
        // Acting as the user: nothing is flagged.
        assert!(
            mark_orchestrated(row.clone(), &[], None, None)
                .pulls
                .iter()
                .all(|p| !p.by_orchestrator)
        );
        // With the care marks: only the person's pull without a care label is outside the care.
        let mut handed = row.clone();
        handed.pulls[2].labels = vec!["gitoodo:care".into()];
        let profile = crate::orchestration::config::Profile::default();
        let outside: Vec<bool> =
            mark_orchestrated(handed.clone(), &bots, Some((&profile, "gitoodo")), None)
                .pulls
                .iter()
                .map(|p| p.outside_care)
                .collect();
        assert_eq!(outside, [false, true, false]);
        // With the dispatcher's orphan book: its mark for this account's pull request.
        let mut book = crate::care_order::orphan::Book::default();
        book.pulls.insert(
            crate::care_order::orphan::key("acc", "a/b", 2),
            crate::care_order::orphan::Entry {
                mark: crate::care_order::orphan::Mark::Left,
                head: "abc".into(),
                question: None,
                at: 0,
            },
        );
        let marks: Vec<_> = mark_orchestrated(handed, &bots, None, Some(("acc", &book)))
            .pulls
            .iter()
            .map(|p| p.orphan)
            .collect();
        assert_eq!(
            marks,
            [None, Some(crate::care_order::orphan::Mark::Left), None]
        );
        // An issue the bot opened waits only with an open question card for the user.
        let mut quiet = entry("a/b", 4);
        quiet.author = "alice-bot".into();
        assert!(waits_on_orchestrator(&quiet, &bots));
        let mut asking = quiet.clone();
        asking.blocks = crate::question::parse_questions(
            "<!-- gitoodo:questions v2 id=\"one\" kind=\"worker\" -->\n\
             1. Which?\n   a) One\n   b) Two\n   Recommendation: a\n\
             <!-- /gitoodo:questions -->\n",
        );
        assert!(!asking.blocks.is_empty());
        assert!(!waits_on_orchestrator(&asking, &bots));
        assert!(!waits_on_orchestrator(&entry("a/b", 5), &bots));
    }

    #[test]
    fn duplicates_across_views_collapse() {
        let mut entries = Vec::new();
        for e in [
            entry("a/b", 1),
            entry("a/b", 1),
            entry("a/b", 2),
            entry("c/d", 1),
        ] {
            push_unique(&mut entries, e);
        }
        let ids: Vec<String> = entries.iter().map(|e| question_id(&to_issue(e))).collect();
        assert_eq!(ids, ["a/b#1", "a/b#2", "c/d#1"]);
    }

    #[test]
    fn disabled_repos_are_dropped() {
        let repo = |name: &str| Repo {
            full_name: name.into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        };
        let kept = enabled_repos(vec![repo("o/a"), repo("o/b"), repo("o/c")], &["o/b"]);
        let names: Vec<&str> = kept.iter().map(|r| r.full_name.as_str()).collect();
        assert_eq!(names, ["o/a", "o/c"]);
        assert_eq!(enabled_repos(vec![repo("o/a")], &[]).len(), 1);
    }

    #[test]
    fn repo_names_sort_case_insensitively() {
        let repo = |name: &str| Repo {
            full_name: name.into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        };
        let names = repo_names_of(&[repo("o/b"), repo("O/a"), repo("o/c"), repo("o/b")]);
        assert_eq!(names, ["O/a", "o/b", "o/c"]);
    }

    #[test]
    fn rate_limit_keeps_retry_after() {
        let err = FetchError::from(SnapshotError::RateLimited(Some(Duration::from_secs(90))));
        assert_eq!(
            err,
            FetchError::RateLimited {
                retry_after: Some(Duration::from_secs(90))
            }
        );
        let unreachable = FetchError::from(SnapshotError::Unreachable);
        assert_eq!(unreachable.cause(), super::super::SyncCause::Unreachable);
        assert_eq!(unreachable.to_string(), "the server is unreachable");
        let scope = FetchError::from(SnapshotError::MissingScope("read:issue".into()));
        assert_eq!(
            serde_json::to_value(scope.cause()).unwrap(),
            serde_json::json!({ "code": "missing_scope", "scope": "read:issue" })
        );
        assert_eq!(scope.to_string(), "the token lacks the scope read:issue");
    }
    #[tokio::test]
    async fn every_poll_lists_the_repos_also_without_a_counting_view() {
        let fetched = fetch_account(
            &Fake(Vec::new()),
            "http://x",
            "a",
            &[view("a", "needs-me", false)],
            FetchOptions {
                disabled: &["o/r"],
                status_mapping: &StatusMapping::default(),
                stale: &StaleConfig::default(),
                with_dashboard: false,
                orchestrator: &[],
                care: None,
                orphans: None,
                asking: None,
                progress: None,
            },
        )
        .await
        .unwrap();
        // The switched-off repo stays in the full listing, out of the enabled ones.
        assert_eq!(fetched.listed, vec!["o/r".to_owned()]);
        assert!(fetched.repos.is_empty());
    }

    #[tokio::test]
    async fn progress_names_the_listing_and_each_repo_once() {
        let steps = std::sync::Mutex::new(Vec::new());
        let record = |step: FetchStep| steps.lock().unwrap().push(step);
        let views = [view("a", "needs-me", true), view("b", "other", true)];
        fetch_account(
            &Fake(vec![issue(1, &["needs-me"], true)]),
            "http://x",
            "a",
            &views,
            FetchOptions {
                disabled: &[],
                status_mapping: &StatusMapping::default(),
                stale: &StaleConfig::default(),
                with_dashboard: false,
                orchestrator: &[],
                care: None,
                orphans: None,
                asking: None,
                progress: Some(&record),
            },
        )
        .await
        .unwrap();
        // Two views read the repo, but it is through only after the last one.
        assert_eq!(
            steps.into_inner().unwrap(),
            [
                FetchStep::Listed(vec!["o/r".into()]),
                FetchStep::Reading {
                    name: "o/r".into(),
                    pass: ReadPass::Questions
                },
                FetchStep::Reading {
                    name: "o/r".into(),
                    pass: ReadPass::Questions
                },
                FetchStep::Repo {
                    name: "o/r".into(),
                    row: None,
                    failed: false
                },
            ]
        );
    }

    /// Forge with two repos; reading `o/b` fails, `o/a` has no issues.
    struct Flaky;

    #[async_trait]
    impl ForgeAdapter for Flaky {
        async fn current_user(&self) -> Result<User, ForgeError> {
            Fake(Vec::new()).current_user().await
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(["o/a", "o/b"]
                .iter()
                .enumerate()
                .map(|(i, name)| Repo {
                    full_name: (*name).into(),
                    owner: "o".into(),
                    size_kb: None,
                    forge_id: i as u64,
                    html_url: format!("http://x/{name}"),
                })
                .collect())
        }
        async fn list_issues(&self, repo: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            if repo.full_name == "o/b" {
                return Err(ForgeError::server(502));
            }
            Ok(Vec::new())
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            Ok(Vec::new())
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
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn progress_names_a_failed_repo_and_goes_on() {
        let steps = std::sync::Mutex::new(Vec::new());
        let record = |step: FetchStep| steps.lock().unwrap().push(step);
        fetch_account(
            &Flaky,
            "http://x",
            "a",
            &[view("a", "needs-me", true)],
            FetchOptions {
                disabled: &[],
                status_mapping: &StatusMapping::default(),
                stale: &StaleConfig::default(),
                with_dashboard: false,
                orchestrator: &[],
                care: None,
                orphans: None,
                asking: None,
                progress: Some(&record),
            },
        )
        .await
        .unwrap();
        let reading = |name: &str| FetchStep::Reading {
            name: name.into(),
            pass: ReadPass::Questions,
        };
        let through = |name: &str, failed: bool| FetchStep::Repo {
            name: name.into(),
            row: None,
            failed,
        };
        assert_eq!(
            steps.into_inner().unwrap(),
            [
                FetchStep::Listed(vec!["o/a".into(), "o/b".into()]),
                reading("o/a"),
                through("o/a", false),
                reading("o/b"),
                through("o/b", true),
            ]
        );
    }
}
