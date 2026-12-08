//! Per-account snapshot of the "questions for me" view.

use crate::addressee::Asking;
use crate::answer::{forwarded_ids, marker_answer_id, parse_plain_answer};
use crate::forge::{ForgeAdapter, ForgeError, url::rewrite_origin};
use crate::model::{Comment, Issue, IssueKind, IssueQuery, Repo};
use crate::question::{QuestionBlock, parse_questions};
use crate::store::views::IssueFilterConfig;
use serde::Serialize;
use std::time::Duration;
use time::OffsetDateTime;

/// One open item waiting for me.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuestionEntry {
    pub repo: String,
    pub number: u64,
    pub title: String,
    /// Who opened the issue or pull request; the bundled approvals show it (#705). Empty in
    /// snapshots written before the field existed.
    #[serde(default)]
    pub author: String,
    /// Opened through the account's configured origin (see `forge::url::rewrite_origin`).
    pub url: String,
    /// Author of the last comment, or of the issue when nobody commented.
    pub last_commenter: String,
    /// Time of the last comment, or the issue's last update when nobody commented; the UI
    /// derives the age of the waiting item from it.
    #[serde(with = "time::serde::rfc3339")]
    pub waiting_since: OffsetDateTime,
    /// Valid question cards from the body and the comments; empty when there are none.
    pub blocks: Vec<QuestionBlock>,
    /// Issue or pull request; answering posts the comment through the matching endpoint.
    pub kind: IssueKind,
    /// Issue body as Markdown; the UI renders it sanitized.
    pub body: String,
    /// Last [`RECENT_COMMENTS`] comments, oldest first.
    pub comments: Vec<Comment>,
    /// Task list of the body (`- [ ] …`); a task for the human shows it as its acceptance
    /// checklist (see `human_task`).
    #[serde(default)]
    pub checklist: Vec<crate::human_task::ChecklistItem>,
    /// The whole history, oldest first, for the phone's
    /// detail page reads it page by page (`item`, #2114). Left out of the item's JSON, so the
    /// window and the phone's list stay as small as before.
    #[serde(skip)]
    pub history: std::sync::Arc<[Comment]>,
}

/// How many of the latest comments a snapshot carries for the detail view.
pub const RECENT_COMMENTS: usize = 3;

/// Why a snapshot could not be built, reduced to what the user can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    InvalidToken,
    MissingScope(String),
    Unreachable,
    Tls,
    RateLimited(Option<Duration>),
    /// Anything else (rate limit, server error, bad payload); text is free of secrets.
    Other(String),
}

impl SnapshotError {
    /// Maps an adapter error; `adapter` is asked for the scope name when a 403 does not name one.
    pub async fn from_forge(err: ForgeError, adapter: &dyn ForgeAdapter) -> Self {
        match err {
            ForgeError::Unauthorized => Self::InvalidToken,
            ForgeError::Forbidden {
                missing_scope: Some(scope),
            } => Self::MissingScope(scope),
            ForgeError::Forbidden {
                missing_scope: None,
            } => {
                match adapter
                    .missing_scopes()
                    .await
                    .ok()
                    .and_then(|s| s.into_iter().next())
                {
                    Some(scope) => Self::MissingScope(scope),
                    None => Self::Other(
                        ForgeError::Forbidden {
                            missing_scope: None,
                        }
                        .to_string(),
                    ),
                }
            }
            ForgeError::Unreachable => Self::Unreachable,
            ForgeError::Tls => Self::Tls,
            ForgeError::RateLimited { retry_after } => Self::RateLimited(retry_after),
            other => Self::Other(other.to_string()),
        }
    }
}

/// Translates the view filter into the adapter's server-side query. "Assigned to me" is not
/// sent: an open card addressed to me counts as mine without an assignment (see
/// [`waits_for_me`]), so the assignment is checked locally.
#[must_use]
pub fn issue_query(filter: &IssueFilterConfig) -> IssueQuery {
    IssueQuery {
        labels: filter.labels_include.clone(),
        assignee: None,
        kind: filter.kind,
    }
}

/// Builds the snapshot of one account (`account_id`, forge origin `base_url`) for `filter`.
///
/// # Errors
/// [`SnapshotError`] for the first failing request.
pub async fn question_snapshot(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    account_id: &str,
    filter: &IssueFilterConfig,
    repos: &[Repo],
) -> Result<Vec<QuestionEntry>, SnapshotError> {
    question_snapshot_each(
        adapter,
        base_url,
        account_id,
        filter,
        repos,
        None,
        &|_, _| {},
    )
    .await
}

/// Where one repo of a per-repo pass stands (#940): its requests start, or it is through
/// (read, or skipped because it failed while the others go on).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoTurn {
    /// The pass starts reading the repo.
    Start,
    /// The repo is through: read, or skipped without a request.
    Done,
    /// The repo could not be read this round; the pass goes on with the others.
    Failed,
}

/// [`question_snapshot`] that names every repo as it starts and once it is through (#940),
/// also a skipped or failed one, so a caller can show each repo as it arrives.
///
/// # Errors
/// As [`question_snapshot`].
pub async fn question_snapshot_each(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    account_id: &str,
    filter: &IssueFilterConfig,
    repos: &[Repo],
    asking: Option<&Asking>,
    on_repo: &(dyn Fn(&str, RepoTurn) + Send + Sync),
) -> Result<Vec<QuestionEntry>, SnapshotError> {
    if !covers_account(filter, account_id) {
        for repo in repos {
            on_repo(&repo.full_name, RepoTurn::Done);
        }
        return Ok(Vec::new());
    }
    match build(
        adapter, base_url, account_id, filter, repos, asking, on_repo,
    )
    .await
    {
        Ok(entries) => Ok(entries),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await),
    }
}

async fn build(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    account_id: &str,
    filter: &IssueFilterConfig,
    repos: &[Repo],
    asking: Option<&Asking>,
    on_repo: &(dyn Fn(&str, RepoTurn) + Send + Sync),
) -> Result<Vec<QuestionEntry>, ForgeError> {
    let me = adapter.current_user().await?.login;
    let query = issue_query(filter);
    let mut entries = Vec::new();
    // One repo that cannot be read never hides the others (docs/robustness.md); only when
    // every repo fails is the account's fetch an error.
    let mut isolation = crate::isolation::RepoIsolation::new("sync.repo_error");
    for repo in repos {
        if !covers_repo(filter, account_id, &repo.full_name) {
            on_repo(&repo.full_name, RepoTurn::Done);
            continue;
        }
        on_repo(&repo.full_name, RepoTurn::Start);
        let read = repo_entries(adapter, base_url, filter, repo, &query, (&me, asking)).await;
        if let Some(found) = isolation.check(&repo.full_name, read) {
            entries.extend(found);
            on_repo(&repo.full_name, RepoTurn::Done);
        } else {
            on_repo(&repo.full_name, RepoTurn::Failed);
        }
    }
    isolation.finish(entries)
}

/// The entries of `repo` that wait for `me`.
async fn repo_entries(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    filter: &IssueFilterConfig,
    repo: &Repo,
    query: &IssueQuery,
    (me, asking): (&str, Option<&Asking>),
) -> Result<Vec<QuestionEntry>, ForgeError> {
    let mut entries = Vec::new();
    // Logins (lower case) a card names: whether they are a trusted person of the repo.
    let mut people = People::new();
    for issue in open_matching(adapter, repo, query).await? {
        if let Some(entry) = issue_entry(
            adapter,
            base_url,
            filter,
            repo,
            &issue,
            (me, asking),
            &mut people,
        )
        .await?
        {
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// The open items of `repo` that match `query`, picked from [`ForgeAdapter::open_items`]: inside
/// the sync's read scope the forge only lists what changed since the last poll (#1695), and a
/// label filter on the forge would hide an item that lost its label.
pub(super) async fn open_matching(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    query: &IssueQuery,
) -> Result<Vec<Issue>, ForgeError> {
    if !crate::forge::read_cache::active() {
        return adapter.list_issues(repo, query).await;
    }
    let has =
        |issue: &Issue, label: &String| issue.labels.iter().any(|l| l.eq_ignore_ascii_case(label));
    let mut items = match adapter.open_items(repo).await {
        Ok(items) => items,
        // A GitLab project may expose issues and merge requests independently.
        Err(ForgeError::Forbidden { .. } | ForgeError::NotFound) if query.kind.is_some() => {
            return adapter.list_issues(repo, query).await;
        }
        Err(err) => return Err(err),
    };
    items.retain(|issue| {
        issue.open
            && query.kind.is_none_or(|k| k == issue.kind)
            && query.labels.iter().all(|label| has(issue, label))
            && query
                .assignee
                .as_ref()
                .is_none_or(|a| issue.assignees.iter().any(|x| x.eq_ignore_ascii_case(a)))
    });
    Ok(items)
}

/// Logins (lower case) a card names, and whether they are a trusted person of the repo.
type People = std::collections::BTreeMap<String, bool>;

/// The entry of one open `issue` of `repo` when it waits for `me` under `filter`.
async fn issue_entry(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    filter: &IssueFilterConfig,
    repo: &Repo,
    issue: &Issue,
    (me, asking): (&str, Option<&Asking>),
    people: &mut People,
) -> Result<Option<QuestionEntry>, ForgeError> {
    if !issue.open || !matches_criteria(filter, issue) {
        return Ok(None);
    }
    let comments = adapter
        .list_comments(repo, issue.number, issue.kind)
        .await?;
    let last = last_commenter(issue, &comments);
    let last_body = comments
        .last()
        .map_or(issue.body.as_str(), |c| c.body.as_str());
    if hidden_by_my_last_comment(filter, &last, last_body, me) {
        return Ok(None);
    }
    // The cards as the repo's deciders read them (#1511); "for me" is the account's asked login.
    let deciders = asking.map(|a| a.deciders(&repo.full_name, &issue.labels));
    let blocks = blocks_for(issue, &comments, deciders.as_ref());
    let me = asking.map_or(me, |a| a.asked.as_str());
    // A card for a login nobody trusted holds on this forge (a guessed handle, #904)
    // reaches nobody else: it stays mine.
    for login in unknown_addressees(&blocks, me, people) {
        let known = crate::orchestration::intake::trusted_on_forge(adapter, repo, &login).await;
        people.insert(login, known);
    }
    let blocks = for_me_when_unknown(blocks, me, people);
    if addressed_to_others(&blocks, me) || !waits_for_me(filter, issue, &blocks, me) {
        return Ok(None);
    }
    let url = rewrite_origin(&issue.html_url, base_url).unwrap_or_else(|_| issue.html_url.clone());
    Ok(Some(QuestionEntry {
        repo: issue.repo.clone(),
        number: issue.number,
        title: issue.title.clone(),
        author: issue.author.clone(),
        url,
        last_commenter: last,
        waiting_since: waiting_since(issue, &comments),
        blocks,
        kind: issue.kind,
        body: issue.body.clone(),
        comments: comments[comments.len().saturating_sub(RECENT_COMMENTS)..].to_vec(),
        checklist: crate::human_task::checklist(&issue.body),
        history: comments.into(),
    }))
}

/// What a targeted read of one issue found (#939): its title, and its entry when it waits for
/// the account's user under one of the filters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRead {
    pub title: String,
    pub entry: Option<QuestionEntry>,
    /// `entry` was found only by a view whose tray counter is off (#1376).
    pub quiet: bool,
}

/// Reads the single issue `number` of `repo` again, as a full poll would see it under `filters`
/// (every "waiting for me" view, the ones that count in the tray first), so a question a worker just asked shows at once instead of
/// after the next poll (#939). The account's `orchestrator` logins hide what they opened without
/// a card, as in [`super::fetch_account`].
///
/// # Errors
/// [`SnapshotError`] for the first failing request.
pub async fn read_issue(
    adapter: &dyn ForgeAdapter,
    base_url: &str,
    account_id: &str,
    filters: &[&IssueFilterConfig],
    repo: &Repo,
    number: u64,
    (orchestrator, asking): (&[String], Option<&Asking>),
) -> Result<IssueRead, SnapshotError> {
    let read = async {
        let me = adapter.current_user().await?.login;
        let issue = adapter.get_issue(repo, number, IssueKind::Issue).await?;
        let mut people = People::new();
        let mut entry = None;
        let mut quiet = false;
        for filter in filters {
            if !covers_repo(filter, account_id, &repo.full_name) {
                continue;
            }
            quiet = !filter.counts_in_tray;
            entry = issue_entry(
                adapter,
                base_url,
                filter,
                repo,
                &issue,
                (&me, asking),
                &mut people,
            )
            .await?;
            if entry.is_some() {
                break;
            }
        }
        let entry = entry.filter(|e| !super::fetch::waits_on_orchestrator(e, orchestrator));
        Ok::<_, ForgeError>(IssueRead {
            title: issue.title,
            quiet: quiet && entry.is_some(),
            entry,
        })
    };
    match read.await {
        Ok(read) => Ok(read),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await),
    }
}

/// Whether `filter` covers the account `account_id`; an empty account list covers all (#146).
#[must_use]
pub fn covers_account(filter: &IssueFilterConfig, account_id: &str) -> bool {
    filter.accounts.is_empty() || filter.accounts.iter().any(|a| a == account_id)
}

/// Whether `filter` covers the repo `full_name` of the account `account_id`: the account is
/// covered and the repo scope is "all" or names this repo of this account (#146).
#[must_use]
pub fn covers_repo(filter: &IssueFilterConfig, account_id: &str, full_name: &str) -> bool {
    covers_account(filter, account_id) && filter.repos.covers(account_id, full_name)
}

/// Whether `issue` passes the kind, label and assignment criteria of `filter` for the login `me`.
/// The forge query already narrows by kind, included labels and assignee; this check repeats it
/// so a forge that ignores a query parameter cannot widen the view. Labels and logins compare
/// without regard to ASCII case, as the forges treat them.
#[must_use]
pub fn matches_issue(filter: &IssueFilterConfig, issue: &Issue, me: &str) -> bool {
    matches_criteria(filter, issue) && (!filter.assigned_to_me || assigned_to(issue, me))
}

/// The kind and label criteria of `filter`, without the assignment.
fn matches_criteria(filter: &IssueFilterConfig, issue: &Issue) -> bool {
    let has = |label: &String| issue.labels.iter().any(|l| l.eq_ignore_ascii_case(label));
    filter.kind.is_none_or(|kind| kind == issue.kind)
        && filter.labels_include.iter().all(has)
        && !filter.labels_exclude.iter().any(has)
}

fn assigned_to(issue: &Issue, me: &str) -> bool {
    issue.assignees.iter().any(|a| a.eq_ignore_ascii_case(me))
}

/// Whether the assignment criterion of `filter` lets the item through for `me`: it is off, I am
/// assigned, or one of the open cards (`blocks`) asks me by login. A question addressed to me
/// waits for me even when nobody assigned me, e.g. the classifier's approval question in a repo
/// without a configured human, or a card an agent posted through the skill.
#[must_use]
pub fn waits_for_me(
    filter: &IssueFilterConfig,
    issue: &Issue,
    blocks: &[QuestionBlock],
    me: &str,
) -> bool {
    !filter.assigned_to_me
        || assigned_to(issue, me)
        || blocks.iter().any(|b| {
            b.mention
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(me))
        })
}

/// Whether `filter` hides an item because its last comment (`last`, text `body`) is by `me`.
/// A comment Gitoodo or a worker wrote with my account (a question, a status note) is not mine
/// (#764): it carries a Gitoodo marker, see [`crate::authorship`].
#[must_use]
pub fn hidden_by_my_last_comment(
    filter: &IssueFilterConfig,
    last: &str,
    body: &str,
    me: &str,
) -> bool {
    filter.hide_if_my_comment_last && crate::authorship::by_person(last, body, me)
}

fn last_commenter(issue: &Issue, comments: &[Comment]) -> String {
    comments
        .last()
        .map_or_else(|| issue.author.clone(), |c| c.author.clone())
}

fn waiting_since(issue: &Issue, comments: &[Comment]) -> OffsetDateTime {
    comments.last().map_or(issue.updated_at, |c| c.created_at)
}

/// The logins (lower case) the cards name besides `me` that `people` does not know yet.
fn unknown_addressees(
    blocks: &[QuestionBlock],
    me: &str,
    people: &std::collections::BTreeMap<String, bool>,
) -> Vec<String> {
    let mut logins: Vec<String> = blocks
        .iter()
        .filter_map(|b| b.mention.as_deref())
        .filter(|m| !m.eq_ignore_ascii_case(me))
        .map(str::to_ascii_lowercase)
        .filter(|m| !people.contains_key(m))
        .collect();
    logins.sort();
    logins.dedup();
    logins
}

/// `blocks` with every card addressed to a login that is no trusted person of the repo
/// (`people`, lower case; unknown counts as untrusted) addressed to `me` instead (#904): a worker
/// that guessed a handle (a social media name from the repo) must not hide its question from
/// everyone. Answers by untrusted logins never count anyway.
#[must_use]
pub fn for_me_when_unknown(
    mut blocks: Vec<QuestionBlock>,
    me: &str,
    people: &std::collections::BTreeMap<String, bool>,
) -> Vec<QuestionBlock> {
    for block in &mut blocks {
        let foreign = block.mention.as_deref().is_some_and(|m| {
            !m.eq_ignore_ascii_case(me)
                && !people
                    .get(&m.to_ascii_lowercase())
                    .copied()
                    .unwrap_or(false)
        });
        if foreign {
            block.mention = Some(me.to_owned());
        }
    }
    blocks
}

/// Whether every open card of an item names another person than `me` (#704): a question
/// forwarded or routed to someone else is not a question for me. Items without cards stay.
#[must_use]
pub fn addressed_to_others(blocks: &[QuestionBlock], me: &str) -> bool {
    !blocks.is_empty()
        && blocks.iter().all(|b| {
            b.mention
                .as_deref()
                .is_some_and(|m| !m.eq_ignore_ascii_case(me))
        })
}

/// Cards of the body, then of each comment in order; the first occurrence of an id wins.
/// Cards that a later comment already answered are dropped (`docs/question-format.md`,
/// "Detecting an answered question"): a card naming a login in its header (`mention`) only when
/// the last comment after it a person wrote (Gitoodo's own comments skipped) is that person's; a card without one by an answer
/// marker with its id or by a plain reply (`1c`, from anyone) that fits the latest card asked
/// before it; any card by a later forward marker with its id. Gitoodo's own comments never answer
/// (the answer and forward markers are a person's). No label is involved.
#[must_use]
pub fn blocks_of(issue: &Issue, comments: &[Comment]) -> Vec<QuestionBlock> {
    blocks_for(issue, comments, None)
}

/// [`blocks_of`] as the repository's `deciders` read them (#1511): a card that names a login
/// nobody asks (a placeholder, an agent account) is the decider's card, so the decider's answer
/// counts and the card shows for them ([`Deciders::readdress`]).
#[must_use]
pub fn blocks_for(
    issue: &Issue,
    comments: &[Comment],
    deciders: Option<&crate::addressee::Deciders>,
) -> Vec<QuestionBlock> {
    // Position 0 is the body, comment `c` has position `c + 1`.
    let mut blocks: Vec<(usize, QuestionBlock)> = Vec::new();
    let bodies =
        std::iter::once(issue.body.as_str()).chain(comments.iter().map(|c| c.body.as_str()));
    for (position, body) in bodies.enumerate() {
        let forwarded = !forwarded_ids(body).is_empty();
        for block in parse_questions(body) {
            if !blocks.iter().any(|(_, b)| b.id == block.id) {
                let block = match deciders {
                    Some(deciders) => deciders.readdress(block, forwarded),
                    None => block,
                };
                blocks.push((position, block));
            }
        }
    }
    let answered = |position: usize, block: &QuestionBlock| {
        // The comments after the card with their positions.
        let later = || {
            comments
                .iter()
                .enumerate()
                .skip(position)
                .map(|(c, comment)| (c + 1, comment))
        };
        if later().any(|(_, c)| forwarded_ids(&c.body).contains(&block.id)) {
            return true;
        }
        match block.mention.as_deref() {
            // Only the asked person answers, by hand: Gitoodo's own notes under the same login
            // (status, lease, a further card) carry a marker and do not (#764), and a fitting
            // reply by anyone else leaves the card waiting for them. Gitoodo's comments after the
            // answer (a worker's lease) leave it answered (#903).
            // An answer marker of the asked person with this card's id answers it for good: a later
            // remark by someone else (a status note without Gitoodo's marker) never reopens it
            // (whispaste#1756, #976).
            Some(login) => {
                later().any(|(_, c)| {
                    crate::authorship::by_person(&c.author, &c.body, login)
                        && marker_answer_id(&c.body).as_deref() == Some(block.id.as_str())
                }) || crate::authorship::last_by_a_person(&comments[position.min(comments.len())..])
                    .is_some_and(|c| crate::authorship::by_person(&c.author, &c.body, login))
            }
            None => later().any(|(at, comment)| {
                if crate::authorship::is_automated(&comment.body) {
                    return false;
                }
                if marker_answer_id(&comment.body).as_deref() == Some(block.id.as_str()) {
                    return true;
                }
                let latest = blocks.iter().rfind(|(p, _)| *p < at);
                latest.is_some_and(|(_, b)| b.id == block.id)
                    && parse_plain_answer(&comment.body, block).is_some()
            }),
        }
    };
    blocks
        .iter()
        .filter(|(position, block)| !answered(*position, block))
        .map(|(_, block)| block.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::views::{RepoScope, WatchedRepo};

    fn issue(body: &str) -> Issue {
        Issue {
            repo: "o/r".into(),
            number: 1,
            kind: IssueKind::Issue,
            title: "t".into(),
            body: body.into(),
            labels: vec![],
            assignees: vec![],
            author: "bot".into(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    fn comment(body: &str) -> Comment {
        Comment {
            id: 1,
            author: "me".into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    fn ids(issue: &Issue, comments: &[&str]) -> Vec<String> {
        let comments: Vec<_> = comments.iter().map(|b| comment(b)).collect();
        blocks_of(issue, &comments)
            .into_iter()
            .map(|b| b.id)
            .collect()
    }

    const STRICT: &str = "<!-- gitoodo:questions v2 id=\"q1\" kind=\"worker\" -->\n1. Go? (yes/no)\n<!-- /gitoodo:questions -->";
    const NEXT: &str = "<!-- gitoodo:questions v2 id=\"q2\" kind=\"worker\" -->\n1. Again? (yes/no)\n<!-- /gitoodo:questions -->";
    const ASKED: &str = "<!-- gitoodo:questions v2 id=\"q3\" kind=\"approval\" -->\n@me **Me**\n\n1. Go? (yes/no)\n<!-- /gitoodo:questions -->";

    #[test]
    fn marker_answers_close_only_their_card() {
        let body = issue(STRICT);
        assert!(ids(&body, &["<!-- gitoodo:answer v2 id=\"q1\" -->\n1 yes"]).is_empty());
        assert_eq!(
            ids(&body, &["<!-- gitoodo:answer v2 id=\"other\" -->\n1 yes"]),
            ["q1"]
        );
    }

    #[test]
    fn plain_replies_close_the_latest_fitting_card() {
        let body = issue(STRICT);
        assert!(ids(&body, &["1 yes"]).is_empty());
        assert_eq!(ids(&body, &["sounds good", "1c", "2 yes"]), ["q1"]);
        // A reply to an older card does not close the newer one, and vice versa.
        assert_eq!(ids(&body, &[NEXT, "1 no"]), ["q1"]);
        assert_eq!(ids(&body, &["1 yes", NEXT]), ["q2"]);
    }

    #[test]
    fn the_asked_humans_last_comment_closes_the_card_without_any_label() {
        let body = issue(ASKED);
        // `comment` is written by "me", the asked human.
        assert!(ids(&body, &["anything at all"]).is_empty());
        assert_eq!(ids(&body, &[]), ["q3"]);
        let other = |b: &str| Comment {
            author: "other".into(),
            ..comment(b)
        };
        let comments = [comment("done"), other("and another thing")];
        assert_eq!(blocks_of(&body, &comments).len(), 1);
    }

    #[test]
    fn an_answer_marker_of_the_asked_human_is_not_reopened_by_a_later_remark() {
        // whispaste#1756 (#976): answered with the app, then a status note of another account
        // without Gitoodo's marker; the card stayed open and asked again.
        let body = issue(ASKED);
        let other = |b: &str| Comment {
            author: "other".into(),
            ..comment(b)
        };
        let answered = [
            comment("<!-- gitoodo:answer v2 id=\"q3\" -->\n1 yes"),
            other("Maintainer: target release v1.5.5."),
        ];
        assert!(blocks_of(&body, &answered).is_empty());
        // The marker must name this card and come from the asked human.
        let wrong_id = [
            comment("<!-- gitoodo:answer v2 id=\"q9\" -->\n1 yes"),
            other("note"),
        ];
        assert_eq!(blocks_of(&body, &wrong_id).len(), 1);
        let by_other = [other("<!-- gitoodo:answer v2 id=\"q3\" -->\n1 yes")];
        assert_eq!(blocks_of(&body, &by_other).len(), 1);
    }

    #[test]
    fn a_card_for_an_unknown_login_is_mine() {
        // whispaste#1473 (#904): addressed to a guessed handle that is nobody on the forge.
        let guessed = ASKED.replace("@me **Me**", "@handle **Handle**");
        let colleague = ASKED.replace("@me **Me**", "@maik **Maik**");
        let body = |text: &str| blocks_of(&issue(text), &[]);
        let mut people = std::collections::BTreeMap::new();
        assert_eq!(
            unknown_addressees(&body(&guessed), "me", &people),
            ["handle"]
        );
        people.insert("handle".to_owned(), false);
        people.insert("maik".to_owned(), true);
        let mine = for_me_when_unknown(body(&guessed), "me", &people);
        assert!(!addressed_to_others(&mine, "me"));
        assert_eq!(mine[0].mention.as_deref(), Some("me"));
        // A trusted colleague keeps the card.
        let theirs = for_me_when_unknown(body(&colleague), "me", &people);
        assert!(addressed_to_others(&theirs, "me"));
        assert!(unknown_addressees(&body(&colleague), "me", &people).is_empty());
    }

    #[test]
    fn gitoodo_comments_after_the_answer_leave_the_card_answered() {
        // whispaste#1722 (#903): the approval was answered, then a worker's lease came; the card
        // stayed answered instead of coming back.
        let body = issue(ASKED);
        let lease = "<!-- gitoodo:lease v1\n{}\n-->\nWorker: w";
        assert!(ids(&body, &["1 yes", lease, lease]).is_empty());
        // Gitoodo's comments alone answer nothing.
        assert_eq!(ids(&body, &[lease]), ["q3"]);
        // A person other than the asked one still leaves the card waiting.
        let other = Comment {
            author: "other".into(),
            ..comment("hm")
        };
        let comments = [comment("1 yes"), comment(lease), other];
        assert_eq!(blocks_of(&body, &comments).len(), 1);
    }

    #[test]
    fn a_forward_marker_keeps_the_old_card_answered_after_the_new_person_replies() {
        let body = issue(ASKED);
        let forward = format!(
            "Forwarded by @me\n\n{}\n{}",
            crate::answer::forward_marker("q3"),
            ASKED
                .replace("q3", "q3-f1")
                .replace("@me **Me**", "@maik **maik**")
        );
        let maik = |b: &str| Comment {
            author: "maik".into(),
            ..comment(b)
        };
        // Right after the forward the asked human wrote last; the new card waits for maik.
        let comments = [comment(&forward)];
        let open = blocks_of(&body, &comments);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, "q3-f1");
        assert!(addressed_to_others(&open, "me"));
        assert!(!addressed_to_others(&open, "MAIK"));
        // Once maik replies, the forward marker still closes the old card.
        let comments = [comment(&forward), maik("1 yes")];
        assert!(blocks_of(&body, &comments).is_empty());
        // Without the marker the old card would open again: the last comment is not mine.
        let unmarked = forward.replace(&crate::answer::forward_marker("q3"), "");
        let comments = [comment(&unmarked), maik("1 yes")];
        let open = blocks_of(&body, &comments);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, "q3");
        // A marker in a code fence does not count.
        assert!(
            crate::answer::forwarded_ids("```\n<!-- gitoodo:forwarded v2 id=\"q3\" -->\n```")
                .is_empty()
        );
        assert_eq!(crate::answer::forwarded_ids(&forward), ["q3"]);
    }

    /// The orchestrator writes with the user's own account (#764): every comment below is by
    /// "me", so only the Gitoodo markers tell the worker's and the dispatcher's comments apart.
    #[test]
    fn same_account_worker_question_is_shown_and_only_a_reply_answers_it() {
        let filter = IssueFilterConfig::default();
        assert!(filter.hide_if_my_comment_last);
        // A worker question posted with my token is visible in "Asked of me".
        assert!(!hidden_by_my_last_comment(&filter, "me", ASKED, "me"));
        let body = issue("Task");
        assert_eq!(ids(&body, &[ASKED]), ["q3"]);
        // A later Gitoodo status note or lease audit under my login is no answer.
        let status = crate::authorship::mark("Status: waiting for the maintainer.");
        let lease = "<!-- gitoodo:lease v1\n{}\n-->\nWorker: w";
        assert_eq!(ids(&body, &[ASKED, &status]), ["q3"]);
        assert_eq!(ids(&body, &[ASKED, lease]), ["q3"]);
        assert!(!hidden_by_my_last_comment(&filter, "me", &status, "me"));
        // Legacy unmarked status notes count as Gitoodo's too.
        let legacy = "gitoodo: dependencies closed or no blocking reason; blocked -> ready.";
        assert_eq!(ids(&body, &[ASKED, legacy]), ["q3"]);
        // My own reply under the same login answers it, and then hides the item.
        let reply = "Go with the second option.";
        assert!(ids(&body, &[ASKED, &status, reply]).is_empty());
        assert!(hidden_by_my_last_comment(&filter, "me", reply, "me"));
        // A plain reply answers it as well.
        assert!(ids(&body, &[ASKED, "1 yes"]).is_empty());
    }

    /// One repo whose issues and comments are fixed; it ignores the query like a lax forge.
    struct Forge(Vec<(Issue, Vec<Comment>)>);

    #[async_trait::async_trait]
    impl ForgeAdapter for Forge {
        async fn user_permission(
            &self,
            _: &Repo,
            login: &str,
        ) -> Result<crate::orchestration::trust::Permission, ForgeError> {
            // "maik" is a colleague with write access; anyone else is unknown here.
            if login == "maik" {
                Ok(crate::orchestration::trust::Permission::Write)
            } else {
                Err(ForgeError::NotFound)
            }
        }
        async fn current_user(&self) -> Result<crate::model::User, ForgeError> {
            Ok(crate::model::User {
                login: "me".into(),
                display_name: None,
                avatar_url: None,
            })
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            unreachable!()
        }
        async fn list_issues(
            &self,
            repo: &Repo,
            query: &IssueQuery,
        ) -> Result<Vec<Issue>, ForgeError> {
            // Unassigned items must be fetched too: a card can ask me without an assignment.
            assert_eq!(query.assignee, None);
            match repo.full_name.as_str() {
                "o/server-error" => return Err(ForgeError::server(500)),
                "o/unsupported" => {
                    return Err(ForgeError::Rejected {
                        status: 501,
                        message: "not supported by this adapter".into(),
                    });
                }
                "o/garbled" => return Err(ForgeError::Decode("garbled".into())),
                "o/timeout" => return Err(ForgeError::Unreachable),
                _ => {}
            }
            Ok(self.0.iter().map(|(i, _)| i.clone()).collect())
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            unreachable!()
        }
        async fn list_comments(
            &self,
            _: &Repo,
            number: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            Ok(self
                .0
                .iter()
                .find(|(i, _)| i.number == number)
                .map(|(_, c)| c.clone())
                .unwrap_or_default())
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
        ) -> Result<Vec<crate::model::LabelCount>, ForgeError> {
            unreachable!()
        }
    }

    fn waiting(
        number: u64,
        assignees: &[&str],
        comments: &[(&str, &str)],
    ) -> (Issue, Vec<Comment>) {
        let issue = Issue {
            number,
            labels: vec!["needs-human".into()],
            assignees: assignees.iter().map(|a| (*a).to_owned()).collect(),
            author: "agent".into(),
            ..issue("A long enough description of the task.")
        };
        let comments = comments
            .iter()
            .map(|(author, body)| Comment {
                author: (*author).into(),
                ..comment(body)
            })
            .collect();
        (issue, comments)
    }

    /// The classifier asks for approval with the user's own account in a repo without a
    /// configured human, so nobody is assigned (reported from a real repo). The default view
    /// ("needs-human", assigned to me, hide my last comment) must still list the question, until
    /// my answer arrives.
    #[tokio::test]
    async fn a_question_to_me_waits_for_me_without_an_assignment() {
        let approval = "<!-- gitoodo:questions v2 id=\"intake-approval-1\" kind=\"approval\" -->\n@me **me** (answer like `1a` or `2 yes`)\n1. Should Gitoodo work on \"x\"? (yes/no)\n<!-- /gitoodo:questions -->\n";
        let to_maik = approval.replace("@me **me**", "@maik **maik**");
        let to_handle = approval.replace("@me **me**", "@handle **handle**");
        let answer = "<!-- gitoodo:answer v2 id=\"intake-approval-1\" -->\n1 yes";
        let forge = Forge(vec![
            // Asked with my own account, last comment: open.
            waiting(1, &[], &[("me", approval)]),
            // Asked, then a worker's note by another account: open.
            waiting(
                2,
                &["agent"],
                &[("me", approval), ("agent", "Lab run is green.")],
            ),
            // Answered by me: gone.
            waiting(3, &[], &[("me", approval), ("me", answer)]),
            // Asks somebody else: not mine.
            waiting(4, &[], &[("me", &to_maik)]),
            // Asks a login nobody holds here (a guessed handle, #904): mine.
            waiting(7, &[], &[("me", &to_handle)]),
            // No card and not assigned to me: not mine.
            waiting(5, &[], &[("agent", "Waiting for the lab.")]),
            // No card but assigned to me: mine, as before.
            waiting(6, &["me"], &[("agent", "Please have a look.")]),
        ]);
        let filter = match crate::store::views::ViewConfig::waiting_for_me().config {
            crate::store::views::ViewType::WaitingForMe(f) => f,
            crate::store::views::ViewType::AgentDashboard(_) => unreachable!(),
        };
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://x/o/r".into(),
        };
        let entries = question_snapshot(&forge, "http://x", "acc", &filter, &[repo])
            .await
            .unwrap();
        let numbers: Vec<u64> = entries.iter().map(|e| e.number).collect();
        assert_eq!(numbers, [1, 2, 7, 6]);
        assert_eq!(entries[0].blocks[0].id, "intake-approval-1");
    }

    /// marketcrow (#1511): a worker's card that names an agent account or a placeholder shows
    /// in "Fragen an mich" of the account whose questions they are, in a repo with a rule. A
    /// forwarded card stays with its person, and without a rule a card keeps its login.
    #[tokio::test]
    async fn a_stray_worker_card_shows_for_the_asked_login() {
        let card = |id: &str, to: &str| {
            format!(
                "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"worker\" -->\n@{to} **{to}**\n\
                 The import drops rows without a date; this decides the reports.\n\
                 1. Skip them? (yes/no)\n<!-- /gitoodo:questions -->\n"
            )
        };
        let forwarded = format!(
            "Forwarded by @me\n{}\n{}",
            crate::answer::forward_marker("q0"),
            card("q0-f1", "maik")
        );
        let forge = Forge(vec![
            waiting(1, &[], &[("agent", &card("q1", "maik"))]),
            waiting(2, &[], &[("agent", &card("q2", "human"))]),
            waiting(3, &[], &[("me", &forwarded)]),
            // gitoodo#1403: the resolver's card names the agent account that opened the issue;
            // the worker and that account are assigned, the person is not.
            waiting(
                4,
                &["gitoodo-worker", "claude-code-agent"],
                &[(
                    "gitoodo-worker",
                    &card("ask-1795171827", "claude-code-agent"),
                )],
            ),
        ]);
        let filter = match crate::store::views::ViewConfig::waiting_for_me().config {
            crate::store::views::ViewType::WaitingForMe(f) => f,
            crate::store::views::ViewType::AgentDashboard(_) => unreachable!(),
        };
        let rule: crate::orchestration::config::RepoConfig =
            serde_json::from_value(serde_json::json!({"account_id": "acc", "full_name": "o/r"}))
                .unwrap();
        let asking = crate::addressee::Asking {
            asked: "me".into(),
            repos: vec![rule],
        };
        let read = |asking: Option<&crate::addressee::Asking>| {
            let forge = &forge;
            let filter = &filter;
            let asking = asking.cloned();
            async move {
                question_snapshot_each(
                    forge,
                    "http://x",
                    "acc",
                    filter,
                    &[named("o/r")],
                    asking.as_ref(),
                    &|_, _| {},
                )
                .await
                .unwrap()
                .iter()
                .map(|e| e.number)
                .collect::<Vec<u64>>()
            }
        };
        assert_eq!(read(Some(&asking)).await, [1, 2, 4]);
        // Without the rule the placeholder and the login nobody trusts here are mine; maik's
        // card is his.
        assert_eq!(read(None).await, [2, 4]);
    }

    fn named(full_name: &str) -> Repo {
        Repo {
            full_name: full_name.into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: format!("http://x/{full_name}"),
        }
    }

    /// docs/robustness.md: repos that fail (500, 501, decode error, timeout) never hide the
    /// questions of the others; only an account where every repo fails is an error.
    #[tokio::test]
    async fn a_failing_repo_never_hides_the_questions_of_the_others() {
        let approval = "<!-- gitoodo:questions v2 id=\"intake-approval-1\" kind=\"approval\" -->\n@me **me** (answer like `1a` or `2 yes`)\n1. Should Gitoodo work on \"x\"? (yes/no)\n<!-- /gitoodo:questions -->\n";
        let forge = Forge(vec![waiting(1, &[], &[("me", approval)])]);
        let filter = match crate::store::views::ViewConfig::waiting_for_me().config {
            crate::store::views::ViewType::WaitingForMe(f) => f,
            crate::store::views::ViewType::AgentDashboard(_) => unreachable!(),
        };
        let broken = ["o/server-error", "o/unsupported", "o/garbled", "o/timeout"];
        let mut repos: Vec<Repo> = broken.iter().map(|n| named(n)).collect();
        repos.insert(2, named("o/r"));
        let entries = question_snapshot(&forge, "http://x", "acc", &filter, &repos)
            .await
            .unwrap();
        assert_eq!(entries.iter().map(|e| e.number).collect::<Vec<_>>(), [1]);
        let only_broken: Vec<Repo> = broken.iter().map(|n| named(n)).collect();
        assert!(
            question_snapshot(&forge, "http://x", "acc", &filter, &only_broken)
                .await
                .is_err()
        );
    }

    fn by(author: &str, body: &str) -> Comment {
        Comment {
            author: author.into(),
            ..comment(body)
        }
    }

    #[test]
    fn a_card_naming_a_login_waits_for_that_person_only() {
        let body = issue(ASKED);
        // A stranger's fitting plain reply or answer marker leaves the card open.
        assert_eq!(blocks_of(&body, &[by("stranger", "1 yes")]).len(), 1);
        let marker = "<!-- gitoodo:answer v2 id=\"q3\" -->\n1 yes";
        assert_eq!(blocks_of(&body, &[by("stranger", marker)]).len(), 1);
        // The asked login answers, plainly, through the app or in any case of the login.
        assert!(blocks_of(&body, &[by("stranger", "1 yes"), by("me", "1 no")]).is_empty());
        assert!(blocks_of(&body, &[by("ME", marker)]).is_empty());
        assert!(blocks_of(&body, &[by("me", "Let me think.")]).is_empty());
    }

    #[test]
    fn a_card_without_a_login_is_answered_by_anyone_fitting() {
        let body = issue(STRICT);
        assert!(blocks_of(&body, &[by("stranger", "1 yes")]).is_empty());
        let marker = "<!-- gitoodo:answer v2 id=\"q1\" -->\n1 yes";
        assert!(blocks_of(&body, &[by("stranger", marker)]).is_empty());
        // A remark that does not fit is no answer.
        assert_eq!(blocks_of(&body, &[by("stranger", "sounds good")]).len(), 1);
    }

    #[test]
    fn gitoodo_comments_never_answer_except_answer_markers() {
        for body in [issue(STRICT), issue(ASKED)] {
            let auto = crate::authorship::mark("1 yes");
            let lease = "<!-- gitoodo:lease v1\n{}\n-->\n1 yes";
            let intake = "1 yes\n<!-- gitoodo:intake-rejected -->";
            for note in [auto.as_str(), lease, intake] {
                assert_eq!(blocks_of(&body, &[by("me", note)]).len(), 1, "{note}");
            }
        }
        // The app's answer comment is the person's.
        let marker = |id: &str| format!("<!-- gitoodo:answer v2 id=\"{id}\" -->\n1 yes");
        assert!(blocks_of(&issue(STRICT), &[by("me", &marker("q1"))]).is_empty());
        assert!(blocks_of(&issue(ASKED), &[by("me", &marker("q3"))]).is_empty());
    }

    #[test]
    fn unmarked_cards_are_answered_like_marked_ones() {
        let body = issue("Need input.\n\n1. Keep it? (yes/no)\n");
        assert_eq!(ids(&body, &[]).len(), 1);
        assert!(ids(&body, &["1 no"]).is_empty());
    }

    fn tagged(labels: &[&str], assignees: &[&str]) -> Issue {
        Issue {
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            assignees: assignees.iter().map(|a| (*a).to_owned()).collect(),
            ..issue("")
        }
    }

    fn criteria() -> IssueFilterConfig {
        IssueFilterConfig {
            hide_if_my_comment_last: false,
            ..IssueFilterConfig::default()
        }
    }

    #[test]
    fn no_criteria_match_everything() {
        let filter = criteria();
        assert!(matches_issue(&filter, &tagged(&[], &[]), "me"));
        assert!(!hidden_by_my_last_comment(&filter, "me", "", "me"));
    }

    #[test]
    fn included_labels_must_all_be_present() {
        let filter = IssueFilterConfig {
            labels_include: vec!["an:mensch".into(), "prio".into()],
            ..criteria()
        };
        assert!(matches_issue(
            &filter,
            &tagged(&["An:Mensch", "prio", "x"], &[]),
            "me"
        ));
        assert!(!matches_issue(&filter, &tagged(&["an:mensch"], &[]), "me"));
        assert!(!matches_issue(&filter, &tagged(&[], &[]), "me"));
    }

    #[test]
    fn any_excluded_label_drops_the_item() {
        let filter = IssueFilterConfig {
            labels_exclude: vec!["wontfix".into(), "status:blockiert".into()],
            ..criteria()
        };
        assert!(matches_issue(&filter, &tagged(&["bug"], &[]), "me"));
        assert!(!matches_issue(
            &filter,
            &tagged(&["bug", "WontFix"], &[]),
            "me"
        ));
    }

    #[test]
    fn assigned_to_me_requires_my_login_among_the_assignees() {
        let filter = IssueFilterConfig {
            assigned_to_me: true,
            ..criteria()
        };
        assert!(matches_issue(&filter, &tagged(&[], &["other", "Me"]), "me"));
        assert!(!matches_issue(&filter, &tagged(&[], &["other"]), "me"));
        assert!(!matches_issue(&filter, &tagged(&[], &[]), "me"));
    }

    #[test]
    fn my_last_comment_hides_only_when_switched_on() {
        let on = IssueFilterConfig {
            hide_if_my_comment_last: true,
            ..criteria()
        };
        assert!(hidden_by_my_last_comment(&on, "ME", "", "me"));
        assert!(!hidden_by_my_last_comment(&on, "bot", "", "me"));
        assert!(!hidden_by_my_last_comment(&criteria(), "me", "", "me"));
    }

    #[test]
    fn criteria_combine_with_and() {
        let filter = IssueFilterConfig {
            labels_include: vec!["an:mensch".into()],
            labels_exclude: vec!["wontfix".into()],
            assigned_to_me: true,
            hide_if_my_comment_last: true,
            ..criteria()
        };
        let fits = tagged(&["an:mensch"], &["me"]);
        assert!(
            matches_issue(&filter, &fits, "me")
                && !hidden_by_my_last_comment(&filter, "bot", "", "me")
        );
        assert!(hidden_by_my_last_comment(&filter, "me", "", "me"));
        assert!(!matches_issue(
            &filter,
            &tagged(&["an:mensch"], &["other"]),
            "me"
        ));
        assert!(!matches_issue(
            &filter,
            &tagged(&["an:mensch", "wontfix"], &["me"]),
            "me"
        ));
        assert!(!matches_issue(&filter, &tagged(&[], &["me"]), "me"));
    }

    fn pull(labels: &[&str], assignees: &[&str]) -> Issue {
        Issue {
            kind: IssueKind::Pull,
            ..tagged(labels, assignees)
        }
    }

    fn watched(account_id: &str, full_name: &str) -> WatchedRepo {
        WatchedRepo {
            account_id: account_id.into(),
            full_name: full_name.into(),
        }
    }

    #[test]
    fn kind_keeps_only_items_of_that_kind() {
        let issues = IssueFilterConfig {
            kind: Some(IssueKind::Issue),
            ..criteria()
        };
        let pulls = IssueFilterConfig {
            kind: Some(IssueKind::Pull),
            ..criteria()
        };
        assert!(matches_issue(&issues, &tagged(&[], &[]), "me"));
        assert!(!matches_issue(&issues, &pull(&[], &[]), "me"));
        assert!(matches_issue(&pulls, &pull(&[], &[]), "me"));
        assert!(!matches_issue(&pulls, &tagged(&[], &[]), "me"));
        // No kind: issues and pull requests.
        assert!(matches_issue(&criteria(), &pull(&[], &[]), "me"));
        assert_eq!(issue_query(&pulls).kind, Some(IssueKind::Pull));
        assert_eq!(issue_query(&criteria()).kind, None);
    }

    #[test]
    fn accounts_restrict_only_when_listed() {
        assert!(covers_account(&criteria(), "any"));
        let filter = IssueFilterConfig {
            accounts: vec!["work".into(), "home".into()],
            ..criteria()
        };
        assert!(covers_account(&filter, "work"));
        assert!(covers_account(&filter, "home"));
        assert!(!covers_account(&filter, "other"));
        // Repos of an account outside the list are never covered, whatever the repo scope.
        assert!(covers_repo(&filter, "work", "o/r"));
        assert!(!covers_repo(&filter, "other", "o/r"));
    }

    #[test]
    fn repo_selection_names_repos_per_account() {
        assert!(covers_repo(&criteria(), "work", "o/anything"));
        let filter = IssueFilterConfig {
            repos: RepoScope::Selection {
                repos: vec![watched("work", "o/app"), watched("home", "me/notes")],
            },
            ..criteria()
        };
        assert!(covers_repo(&filter, "work", "o/app"));
        assert!(covers_repo(&filter, "home", "me/notes"));
        // The same name under another account, or an unselected repo, stays out.
        assert!(!covers_repo(&filter, "home", "o/app"));
        assert!(!covers_repo(&filter, "work", "o/site"));
        let empty = IssueFilterConfig {
            repos: RepoScope::Selection { repos: vec![] },
            ..criteria()
        };
        assert!(!covers_repo(&empty, "work", "o/app"));
    }

    #[test]
    fn new_criteria_combine_with_the_existing_ones() {
        let filter = IssueFilterConfig {
            accounts: vec!["work".into()],
            repos: RepoScope::Selection {
                repos: vec![watched("work", "o/app"), watched("home", "o/app")],
            },
            kind: Some(IssueKind::Pull),
            labels_include: vec!["review".into()],
            labels_exclude: vec!["wip".into()],
            assigned_to_me: true,
            hide_if_my_comment_last: true,
            counts_in_tray: false,
        };
        assert!(covers_repo(&filter, "work", "o/app"));
        assert!(matches_issue(&filter, &pull(&["review"], &["me"]), "me"));
        assert!(!hidden_by_my_last_comment(&filter, "bot", "", "me"));
        // Each criterion alone drops an otherwise fitting item.
        assert!(!covers_repo(&filter, "home", "o/app"), "account");
        assert!(!covers_repo(&filter, "work", "o/site"), "repo");
        let drops = [
            ("kind", tagged(&["review"], &["me"])),
            ("included label", pull(&[], &["me"])),
            ("excluded label", pull(&["review", "WIP"], &["me"])),
            ("assignment", pull(&["review"], &["other"])),
        ];
        for (criterion, item) in drops {
            assert!(!matches_issue(&filter, &item, "me"), "{criterion}");
        }
        assert!(
            hidden_by_my_last_comment(&filter, "me", "", "me"),
            "my last comment"
        );
    }
}
