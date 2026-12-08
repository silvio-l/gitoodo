//! Changes proposed in the orchestrator chat (#340). For these changes,
//! `gitoodo mcp` only validates a `forge_propose_change` call and answers
//! that the human decides. That covers forge writes (comments, labels, status, close, reopen, new
//! issues, answers to question cards) as well as the orchestrator's own state (pausing or resuming
//! a repository, stopping a worker) and a new repository with its local folder (#1654), created
//! through the same path as the app's "New project". The app keeps every proposal it saw in a
//! [`ProposalBook`],
//! shows it with the exact change (target, before/after) and applies it through the core write
//! paths only after the human's OK, at most once. Documented in `docs/orchestrator/chat.md`.

use super::events::ChatEvent;
use super::scope::ChatScope;
use super::session::MCP_SERVER;
use crate::answer::{
    Answer, AnswerError, answer_block, close_issue, find_repo, format_answer, post_comment,
    reopen_issue,
};
use crate::forge::ForgeAdapter;
use crate::forge::url::rewrite_origin;
use crate::labels::{LabelChange, change_labels, set_status, status_change};
use crate::logging::redact::scrub;
use crate::model::{IssueKind, NewIssue};
use crate::question::QuestionBlock;
use crate::status::{Status, StatusMapping};
use crate::sync::SnapshotError;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Mutex, PoisonError};

/// The MCP tool that proposes a change; the model calls it as `mcp__gitoodo__<this>`.
pub const PROPOSE_TOOL: &str = "forge_propose_change";

/// Longest comment or issue body a proposal may carry, in characters.
const MAX_BODY: usize = 60_000;
/// Longest issue title, in characters.
const MAX_TITLE: usize = 256;
/// Longest question block id, in characters.
const MAX_BLOCK_ID: usize = 200;
/// Longest local folder path, in characters.
const MAX_PATH: usize = 4096;

/// Whether `name` (as the chat session reports it) is the propose tool of `gitoodo mcp`.
#[must_use]
pub fn is_propose_tool(name: &str) -> bool {
    name.strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .is_some_and(|(server, tool)| server == MCP_SERVER && tool == PROPOSE_TOOL)
}

/// What a proposal changes; `kind` is the tag the frontend reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Comment {
        body: String,
    },
    Labels {
        add: Vec<String>,
        remove: Vec<String>,
    },
    Status {
        status: Status,
    },
    /// A non-empty `reason` is posted as a comment before closing.
    Close {
        reason: Option<String>,
    },
    Reopen,
    CreateIssue {
        title: String,
        body: String,
        labels: Vec<String>,
    },
    /// The answer to one question card (`block_id`) of the item, posted as a comment in the
    /// question format.
    Answer {
        block_id: String,
        answers: Vec<Answer>,
        free_text: Option<String>,
    },
    /// The repository stops getting new workers (`active` → `paused`); not a forge write.
    PauseRepo,
    /// The repository gets workers again (`paused` → `active`); not a forge write.
    ResumeRepo,
    /// The worker of the item is parked: it ends without a restart; not a forge write.
    StopWorker,
    /// A new repository `repo` (#1654) on the recommended profile, through the app's "New
    /// project" path: optionally with its local `folder` (cloned into when empty, its files
    /// pushed otherwise), then turned on in Gitoodo, paused unless `autopilot`.
    CreateRepo {
        private: bool,
        folder: Option<String>,
        autopilot: bool,
    },
}

impl Change {
    /// Whether the change is applied in Gitoodo itself (repository state, dispatcher) rather than
    /// written to the forge.
    #[must_use]
    pub const fn is_local(&self) -> bool {
        matches!(self, Self::PauseRepo | Self::ResumeRepo | Self::StopWorker)
    }
}

/// One validated proposal: where and what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proposal {
    pub account: String,
    /// `owner/name`.
    pub repo: String,
    /// The item changed; `None` for a new issue.
    pub number: Option<u64>,
    pub item_kind: IssueKind,
    pub change: Change,
}

/// Why a proposal was refused before it reached the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposalError {
    /// The arguments do not describe a change.
    Invalid(String),
    /// The target lies outside the chat's scope.
    OutOfScope(String),
}

fn invalid(text: impl Into<String>) -> ProposalError {
    ProposalError::Invalid(text.into())
}

fn opt_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, ProposalError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(invalid(format!("{key} must be a string"))),
    }
}

fn text_field(
    args: &Map<String, Value>,
    key: &str,
    max: usize,
    required: bool,
) -> Result<String, ProposalError> {
    let text = opt_str(args, key)?.unwrap_or_default().trim().to_owned();
    if required && text.is_empty() {
        return Err(invalid(format!("{key} is required")));
    }
    if text.chars().count() > max {
        return Err(invalid(format!("{key} is longer than {max} characters")));
    }
    Ok(text)
}

fn names(args: &Map<String, Value>, key: &str) -> Result<Vec<String>, ProposalError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| invalid(format!("{key} must be a list of label names")))
            })
            .collect(),
        Some(_) => Err(invalid(format!("{key} must be a list of label names"))),
    }
}

/// The item a change targets: `key` (`account/owner/name#number`), else the chat's item.
fn item_target(
    args: &Map<String, Value>,
    scope: &ChatScope,
) -> Result<(String, String, u64), ProposalError> {
    let target = match opt_str(args, "key")? {
        Some(key) => ChatScope::parse(key.trim()),
        None => Some(scope.clone()),
    };
    match target {
        Some(ChatScope::Item {
            account,
            repo,
            number,
        }) => Ok((account, repo, number)),
        _ => Err(invalid("key must be account/owner/name#number")),
    }
}

/// The rule every repository path segment follows (as the app's project setup checks it).
fn valid_segment(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 100
        && part != "."
        && part != ".."
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn flag(args: &Map<String, Value>, key: &str, default: bool) -> Result<bool, ProposalError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(invalid(format!("{key} must be true or false"))),
    }
}

/// A `create_repo`: the repository's visibility (private unless said otherwise), an optional
/// local folder and whether the autopilot starts right away.
fn create_repo_change(args: &Map<String, Value>) -> Result<Change, ProposalError> {
    let folder = text_field(args, "folder", MAX_PATH, false)?;
    if folder.contains('\0') {
        return Err(invalid("folder must be a path"));
    }
    Ok(Change::CreateRepo {
        private: flag(args, "private", true)?,
        folder: Some(folder).filter(|f| !f.is_empty()),
        autopilot: flag(args, "autopilot", false)?,
    })
}

/// The changes that target a whole repository besides a new issue.
fn repo_change(kind: &str) -> Option<Change> {
    match kind {
        "pause_repo" => Some(Change::PauseRepo),
        "resume_repo" => Some(Change::ResumeRepo),
        _ => None,
    }
}

/// An `answer`: the card's `block_id`, the `answers` (as the app's answer form sends them) and an
/// optional `free_text`; something must be answered.
fn answer_change(args: &Map<String, Value>) -> Result<Change, ProposalError> {
    let block_id = text_field(args, "block_id", MAX_BLOCK_ID, true)?;
    let answers: Vec<Answer> = match args.get("answers") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => {
            serde_json::from_value(value.clone()).map_err(|e| invalid(format!("answers: {e}")))?
        }
    };
    let free_text = text_field(args, "free_text", MAX_BODY, false)?;
    if answers.is_empty() && free_text.is_empty() {
        return Err(invalid("answer needs answers and/or free_text"));
    }
    Ok(Change::Answer {
        block_id,
        answers,
        free_text: Some(free_text).filter(|t| !t.is_empty()),
    })
}

/// The repository of a new issue: `account` and `repo`, else the chat's repository.
fn repo_target(
    args: &Map<String, Value>,
    scope: &ChatScope,
) -> Result<(String, String), ProposalError> {
    let account = opt_str(args, "account")?.map(str::trim);
    let repo = opt_str(args, "repo")?.map(str::trim);
    let (account, repo) = match (account, repo, scope.repo()) {
        (Some(a), Some(r), _) => (a.to_owned(), r.to_owned()),
        (None, None, Some((a, r))) => (a.to_owned(), r.to_owned()),
        _ => return Err(invalid("account and repo (owner/name) are required")),
    };
    match ChatScope::parse(&format!("{account}/{repo}")) {
        Some(ChatScope::Repo { account, repo }) => Ok((account, repo)),
        _ => Err(invalid("repo must be owner/name")),
    }
}

impl Proposal {
    /// Validates the arguments of a [`PROPOSE_TOOL`] call against the chat's `scope`. Shared by
    /// `gitoodo mcp` (which refuses a bad call) and the app (which records a good one), so both
    /// agree on what was proposed.
    ///
    /// # Errors
    /// [`ProposalError`] for arguments that describe no change or a target outside `scope`.
    pub fn from_input(input: &Value, scope: &ChatScope) -> Result<Self, ProposalError> {
        let empty = Map::new();
        let args = match input {
            Value::Object(map) => map,
            Value::Null => &empty,
            _ => return Err(invalid("arguments must be an object")),
        };
        let item_kind = match opt_str(args, "item_kind")? {
            None | Some("issue") => IssueKind::Issue,
            Some("pull") => IssueKind::Pull,
            Some(_) => return Err(invalid("item_kind must be issue or pull")),
        };
        let kind = opt_str(args, "change")?.ok_or_else(|| invalid("change is required"))?;
        // A new repository lies outside every scope by nature; the human's OK decides (#1654).
        let mut scoped = true;
        let (account, repo, number, change) = if kind == "create_repo" {
            if item_kind != IssueKind::Issue {
                return Err(invalid("create_repo creates a repository"));
            }
            let account = opt_str(args, "account")?
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .map(str::to_owned)
                .or_else(|| scope.repo().map(|(a, _)| a.to_owned()))
                .ok_or_else(|| invalid("account and repo (owner/name) are required"))?;
            let repo = opt_str(args, "repo")?
                .map(str::trim)
                .ok_or_else(|| invalid("account and repo (owner/name) are required"))?;
            let Some(ChatScope::Repo { account, repo }) =
                ChatScope::parse(&format!("{account}/{repo}"))
            else {
                return Err(invalid("repo must be owner/name"));
            };
            if !repo.split('/').all(valid_segment) {
                return Err(invalid(
                    "repo names may hold letters, digits, dot, hyphen and underscore",
                ));
            }
            scoped = false;
            (account, repo, None, create_repo_change(args)?)
        } else if let Some(change) = repo_change(kind) {
            let (account, repo) = repo_target(args, scope)?;
            (account, repo, None, change)
        } else if kind == "create_issue" {
            if item_kind != IssueKind::Issue {
                return Err(invalid("create_issue creates an issue"));
            }
            let (account, repo) = repo_target(args, scope)?;
            let change = Change::CreateIssue {
                title: text_field(args, "title", MAX_TITLE, true)?,
                body: text_field(args, "body", MAX_BODY, false)?,
                labels: LabelChange {
                    add: names(args, "labels")?,
                    remove: Vec::new(),
                }
                .normalized()
                .add,
            };
            (account, repo, None, change)
        } else {
            let (account, repo, number) = item_target(args, scope)?;
            let change = match kind {
                "comment" => Change::Comment {
                    body: text_field(args, "body", MAX_BODY, true)?,
                },
                "labels" => {
                    let change = LabelChange {
                        add: names(args, "add")?,
                        remove: names(args, "remove")?,
                    }
                    .normalized();
                    if change.is_empty() {
                        return Err(invalid("labels needs add and/or remove"));
                    }
                    Change::Labels {
                        add: change.add,
                        remove: change.remove,
                    }
                }
                "status" => {
                    let status = args
                        .get("status")
                        .cloned()
                        .and_then(|value| serde_json::from_value::<Status>(value).ok())
                        .ok_or_else(|| {
                            invalid("status must be open, in_progress, in_review, blocked or needs_user")
                        })?;
                    Change::Status { status }
                }
                "close" => {
                    let reason = text_field(args, "reason", MAX_BODY, false)?;
                    Change::Close {
                        reason: Some(reason).filter(|r| !r.is_empty()),
                    }
                }
                "reopen" => Change::Reopen,
                "answer" => answer_change(args)?,
                "stop_worker" => Change::StopWorker,
                _ => {
                    return Err(invalid(
                        "change must be comment, labels, status, close, reopen, create_issue, \
                         answer, pause_repo, resume_repo, stop_worker or create_repo",
                    ));
                }
            };
            (account, repo, Some(number), change)
        };
        if scoped
            && let Some((scope_account, scope_repo)) = scope.repo()
            && (scope_account != account || scope_repo != repo)
        {
            return Err(ProposalError::OutOfScope(format!(
                "{repo} is outside the chat scope ({scope_repo})"
            )));
        }
        Ok(Self {
            account,
            repo,
            number,
            item_kind,
            change,
        })
    }

    /// `owner/name#7` (`!7` for a pull), or `owner/name` for a new issue.
    #[must_use]
    pub fn target(&self) -> String {
        match self.number {
            Some(number) if self.item_kind == IssueKind::Pull => format!("{}!{number}", self.repo),
            Some(number) => format!("{}#{number}", self.repo),
            None => self.repo.clone(),
        }
    }

    /// One line for the model: what waits for the human.
    #[must_use]
    pub fn summary(&self) -> String {
        let target = self.target();
        match &self.change {
            Change::Comment { .. } => format!("comment on {target}"),
            Change::Labels { add, remove } => format!(
                "labels on {target}: add [{}], remove [{}]",
                add.join(", "),
                remove.join(", ")
            ),
            Change::Status { status } => {
                format!("status of {target} to {}", status.standard_label())
            }
            Change::Close { .. } => format!("close {target}"),
            Change::Reopen => format!("reopen {target}"),
            Change::CreateIssue { title, .. } => format!("new issue in {target}: {title}"),
            Change::Answer { block_id, .. } => {
                format!("answer to question card {block_id} on {target}")
            }
            Change::PauseRepo => format!("pause dispatching in {target}"),
            Change::ResumeRepo => format!("resume dispatching in {target}"),
            Change::StopWorker => format!("stop the worker of {target}"),
            Change::CreateRepo { folder, .. } => match folder {
                Some(folder) => format!("new repository {target} with the local folder {folder}"),
                None => format!("new repository {target}"),
            },
        }
    }
}

/// State and labels of an item on one side of a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Side {
    pub open: bool,
    pub labels: Vec<String>,
}

/// The change as the human sees it: the item's title and its state before and after.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub title: Option<String>,
    /// The exact comment an answer posts (the app fills it from the open question card).
    pub body: Option<String>,
    /// `None` for a new issue.
    pub before: Option<Side>,
    /// `None` for a comment, which changes neither state nor labels.
    pub after: Option<Side>,
}

fn has(labels: &[String], name: &str) -> bool {
    labels.iter().any(|l| l.eq_ignore_ascii_case(name))
}

fn relabel(labels: &[String], change: &LabelChange) -> Vec<String> {
    let mut out: Vec<String> = labels
        .iter()
        .filter(|l| !has(&change.remove, l))
        .cloned()
        .collect();
    for name in &change.add {
        if !has(&out, name) {
            out.push(name.clone());
        }
    }
    out
}

/// What applying `proposal` to an item in state `before` leads to.
#[must_use]
pub fn after_of(proposal: &Proposal, before: &Side, mapping: &StatusMapping) -> Option<Side> {
    let side = |open: bool, labels: Vec<String>| Some(Side { open, labels });
    match &proposal.change {
        Change::Comment { .. }
        | Change::Answer { .. }
        | Change::PauseRepo
        | Change::ResumeRepo
        | Change::StopWorker
        | Change::CreateRepo { .. } => None,
        Change::Labels { add, remove } => {
            let change = LabelChange {
                add: add.clone(),
                remove: remove.clone(),
            };
            side(before.open, relabel(&before.labels, &change))
        }
        Change::Status { status } => {
            let change = status_change(&before.labels, *status, mapping);
            side(before.open, relabel(&before.labels, &change))
        }
        Change::Close { .. } => side(false, before.labels.clone()),
        Change::Reopen => side(true, before.labels.clone()),
        Change::CreateIssue { labels, .. } => side(true, labels.clone()),
    }
}

/// Reads the item and shows the change against it. Reads only; never writes.
///
/// # Errors
/// [`AnswerError`] when the item cannot be read.
pub async fn preview(
    adapter: &dyn ForgeAdapter,
    mapping: &StatusMapping,
    proposal: &Proposal,
) -> Result<Preview, AnswerError> {
    let Some(number) = proposal.number else {
        let title = match &proposal.change {
            Change::CreateIssue { title, .. } => Some(title.clone()),
            Change::CreateRepo { .. } => Some(proposal.repo.clone()),
            _ => None,
        };
        let empty = Side {
            open: true,
            labels: Vec::new(),
        };
        let after = matches!(proposal.change, Change::CreateIssue { .. })
            .then(|| after_of(proposal, &empty, mapping))
            .flatten();
        return Ok(Preview {
            title,
            body: None,
            before: None,
            after,
        });
    };
    let repo = find_repo(adapter, &proposal.repo).await?;
    let issue = match adapter.get_issue(&repo, number, proposal.item_kind).await {
        Ok(issue) => issue,
        Err(err) => return Err(SnapshotError::from_forge(err, adapter).await.into()),
    };
    let before = Side {
        open: issue.open,
        labels: issue.labels,
    };
    Ok(Preview {
        title: Some(issue.title),
        body: None,
        after: after_of(proposal, &before, mapping),
        before: Some(before),
    })
}

/// The comment an answer proposal posts on the open question card `block`.
///
/// # Errors
/// [`AnswerError::Invalid`] when the proposal is no answer, the card is no longer open or the
/// answers do not fit it.
pub fn answer_body(
    proposal: &Proposal,
    block: Option<&QuestionBlock>,
) -> Result<String, AnswerError> {
    let Change::Answer {
        answers, free_text, ..
    } = &proposal.change
    else {
        return Err(AnswerError::Invalid("the proposal is no answer".into()));
    };
    let block =
        block.ok_or_else(|| AnswerError::Invalid("the question is no longer open".into()))?;
    format_answer(block, answers, free_text.as_deref())
}

/// Posts an answer proposal on the open question card `block` (the app's answer path) and
/// returns the web page of the comment.
///
/// # Errors
/// [`AnswerError`] as for [`answer_body`], or when the forge refuses the comment.
pub async fn apply_answer(
    adapter: &dyn ForgeAdapter,
    proposal: &Proposal,
    block: Option<&QuestionBlock>,
) -> Result<String, AnswerError> {
    let Change::Answer {
        answers, free_text, ..
    } = &proposal.change
    else {
        return Err(AnswerError::Invalid("the proposal is no answer".into()));
    };
    let (Some(number), Some(block)) = (proposal.number, block) else {
        return Err(AnswerError::Invalid(
            "the question is no longer open".into(),
        ));
    };
    let comment = answer_block(
        adapter,
        &proposal.repo,
        number,
        proposal.item_kind,
        block,
        answers,
        free_text.as_deref(),
    )
    .await?;
    if comment.html_url.is_empty() {
        Ok(item_link(adapter, proposal, number).await)
    } else {
        Ok(comment.html_url)
    }
}

/// Web page of the item after a successful write; the repository page when it cannot be read.
async fn item_link(adapter: &dyn ForgeAdapter, proposal: &Proposal, number: u64) -> String {
    let Ok(repo) = find_repo(adapter, &proposal.repo).await else {
        return String::new();
    };
    match adapter.get_issue(&repo, number, proposal.item_kind).await {
        Ok(issue) => issue.html_url,
        Err(_) => repo.html_url,
    }
}

/// Writes `proposal` through the core write paths (the same ones the app's own buttons use) and
/// returns the web page of the result, exactly as the forge reported it.
///
/// # Errors
/// [`AnswerError`] when the forge refuses or cannot be reached.
pub async fn apply(
    adapter: &dyn ForgeAdapter,
    mapping: &StatusMapping,
    proposal: &Proposal,
) -> Result<String, AnswerError> {
    let (repo, kind) = (proposal.repo.as_str(), proposal.item_kind);
    let Some(number) = proposal.number else {
        let Change::CreateIssue {
            title,
            body,
            labels,
        } = &proposal.change
        else {
            return Err(AnswerError::Invalid("the proposal names no item; a new repository is created through the app's project setup".into()));
        };
        let target = find_repo(adapter, repo).await?;
        let new = NewIssue {
            title: title.clone(),
            body: body.clone(),
            labels: labels.clone(),
            assignees: Vec::new(),
        };
        return match adapter.create_issue(&target, &new).await {
            Ok(issue) => Ok(issue.html_url),
            Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
        };
    };
    let comment_link = match &proposal.change {
        Change::Comment { body } => Some(post_comment(adapter, repo, number, kind, body).await?),
        Change::Labels { add, remove } => {
            let change = LabelChange {
                add: add.clone(),
                remove: remove.clone(),
            };
            change_labels(adapter, repo, number, kind, change).await?;
            None
        }
        Change::Status { status } => {
            set_status(adapter, repo, number, kind, *status, mapping).await?;
            None
        }
        Change::Close { reason } => {
            close_issue(adapter, repo, number, kind, reason.as_deref()).await?
        }
        Change::Reopen => {
            reopen_issue(adapter, repo, number, kind).await?;
            None
        }
        Change::CreateIssue { .. } => {
            return Err(AnswerError::Invalid("a new issue has no number".into()));
        }
        Change::Answer { .. } => {
            return Err(AnswerError::Invalid(
                "an answer needs its open question card".into(),
            ));
        }
        Change::PauseRepo | Change::ResumeRepo | Change::StopWorker => {
            return Err(AnswerError::Invalid("not a forge change".into()));
        }
        Change::CreateRepo { .. } => {
            return Err(AnswerError::Invalid(
                "a new repository has no number".into(),
            ));
        }
    }
    .map(|comment| comment.html_url)
    .filter(|url| !url.is_empty());
    match comment_link {
        Some(url) => Ok(url),
        None => Ok(item_link(adapter, proposal, number).await),
    }
}

/// Removes the user part of every `scheme://user:pass@host` in `text`.
fn strip_userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace())
            .unwrap_or(tail.len());
        let authority = &tail[..end];
        match authority.rfind('@') {
            Some(i) => out.push_str(&authority[i + 1..]),
            None => out.push_str(authority),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// A text that is safe to show: registered secrets and token patterns redacted, credentials in
/// URLs removed.
#[must_use]
pub fn safe_text(text: &str) -> String {
    strip_userinfo(&scrub(text))
}

/// The failure of a write in words, safe to show.
#[must_use]
pub fn error_text(err: &AnswerError) -> String {
    let text = match err {
        AnswerError::Invalid(text) => text.clone(),
        AnswerError::CloseBlocked => {
            "the forge prerequisites for closing are not met; check open dependencies in the browser"
                .to_owned()
        }
        AnswerError::Forge(inner) => match inner {
            SnapshotError::InvalidToken => "the token was rejected by the server".to_owned(),
            SnapshotError::MissingScope(scope) => {
                format!("the token lacks a permission ({scope})")
            }
            SnapshotError::Unreachable => "the server is unreachable".to_owned(),
            SnapshotError::Tls => "the server certificate was rejected".to_owned(),
            SnapshotError::RateLimited(_) => "rate limited, try again later".to_owned(),
            SnapshotError::Other(text) => text.clone(),
        },
        AnswerError::Files { reason, .. } => format!("a file could not be attached ({reason})"),
    };
    safe_text(&text)
}

/// Where a proposal stands; `phase` is the tag the frontend reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum ProposalState {
    /// Waits for the human's OK.
    Pending,
    /// The OK was given; the write runs.
    Applying,
    /// Written; `link` opens the result through the account's origin.
    Applied { link: String },
    /// The write failed; `error` is safe to show. Not retried: a partial write (a close reason
    /// posted, the close refused) must not repeat. The chat can propose it again.
    Failed { error: String },
    /// The human discarded it; nothing was written.
    Discarded,
}

/// Why an OK or a discard was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No proposal with this id was seen in the chat.
    Unknown,
    /// The proposal was already applied, is being applied, failed or was discarded.
    Settled,
}

#[derive(Debug, Clone)]
struct Entry {
    proposal: Proposal,
    state: ProposalState,
}

/// Every proposal of the chat by tool call id, fed from the session's events. It outlives a
/// restart of the session (a scope change keeps the conversation).
#[derive(Debug, Default)]
pub struct ProposalBook {
    scope: ChatScope,
    entries: HashMap<String, Entry>,
}

impl ProposalBook {
    /// The scope new proposals are checked against (the one `gitoodo mcp` runs with).
    pub fn set_scope(&mut self, scope: ChatScope) {
        self.scope = scope;
    }

    /// Records a proposal from a [`PROPOSE_TOOL`] call; forgets it again when `gitoodo mcp`
    /// refused the call. Other events change nothing. Seeing a proposal never writes.
    pub fn observe(&mut self, event: &ChatEvent) {
        match event {
            ChatEvent::ToolUse { id, name, input } if is_propose_tool(name) => {
                if self.entries.contains_key(id) {
                    return;
                }
                if let Ok(proposal) = Proposal::from_input(input, &self.scope) {
                    let entry = Entry {
                        proposal,
                        state: ProposalState::Pending,
                    };
                    self.entries.insert(id.clone(), entry);
                }
            }
            ChatEvent::ToolResult {
                id, is_error: true, ..
            } if self
                .entries
                .get(id)
                .is_some_and(|e| e.state == ProposalState::Pending) =>
            {
                self.entries.remove(id);
            }
            _ => {}
        }
    }

    /// The proposal `id` and its state.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<(&Proposal, &ProposalState)> {
        self.entries.get(id).map(|e| (&e.proposal, &e.state))
    }

    /// Takes the human's OK: a pending proposal moves to applying and is handed out once.
    ///
    /// # Errors
    /// [`Refusal::Unknown`] for an id never seen, [`Refusal::Settled`] for any later OK.
    pub fn begin(&mut self, id: &str) -> Result<Proposal, Refusal> {
        let entry = self.entries.get_mut(id).ok_or(Refusal::Unknown)?;
        if entry.state != ProposalState::Pending {
            return Err(Refusal::Settled);
        }
        entry.state = ProposalState::Applying;
        Ok(entry.proposal.clone())
    }

    /// Records the outcome of the write started by [`Self::begin`].
    pub fn finish(&mut self, id: &str, outcome: Result<String, String>) {
        if let Some(entry) = self.entries.get_mut(id)
            && entry.state == ProposalState::Applying
        {
            entry.state = match outcome {
                Ok(link) => ProposalState::Applied { link },
                Err(error) => ProposalState::Failed { error },
            };
        }
    }

    /// Discards a pending proposal; it can never be applied afterwards.
    ///
    /// # Errors
    /// [`Refusal::Unknown`] for an id never seen, [`Refusal::Settled`] once it is no longer
    /// pending.
    pub fn discard(&mut self, id: &str) -> Result<(), Refusal> {
        let entry = self.entries.get_mut(id).ok_or(Refusal::Unknown)?;
        if entry.state != ProposalState::Pending {
            return Err(Refusal::Settled);
        }
        entry.state = ProposalState::Discarded;
        Ok(())
    }
}

/// The book shared between the session's event callback and the app's commands.
pub type SharedBook = Mutex<ProposalBook>;

/// Locks the book; a poisoned lock still holds consistent entries (every update is one step).
pub fn lock(book: &SharedBook) -> std::sync::MutexGuard<'_, ProposalBook> {
    book.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Applies proposal `id` after the human's OK: claims it in the book (so a second OK is refused
/// even while the first write runs), writes, and records the outcome. `base_url` is the
/// account's configured origin; the link is rewritten to it.
///
/// # Errors
/// [`Refusal`] when the proposal is unknown or no longer pending; nothing is written then.
pub async fn confirm(
    book: &SharedBook,
    id: &str,
    adapter: &dyn ForgeAdapter,
    mapping: &StatusMapping,
    base_url: &str,
) -> Result<ProposalState, Refusal> {
    confirm_with(book, id, |proposal| async move {
        match apply(adapter, mapping, &proposal).await {
            Ok(link) => Ok(rewrite_origin(&link, base_url).unwrap_or(link)),
            Err(err) => Err(error_text(&err)),
        }
    })
    .await
}

/// Like [`confirm`], with the write supplied by the caller: the app applies answers (which need
/// the open question card) and local changes (repository state, dispatcher) itself. `write`
/// runs at most once, only for a pending proposal, and returns the link (may be empty) or an
/// error text; the error text is made safe to show here.
///
/// # Errors
/// [`Refusal`] when the proposal is unknown or no longer pending; `write` does not run then.
pub async fn confirm_with<F, Fut>(
    book: &SharedBook,
    id: &str,
    write: F,
) -> Result<ProposalState, Refusal>
where
    F: FnOnce(Proposal) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let proposal = lock(book).begin(id)?;
    let outcome = write(proposal).await.map_err(|error| safe_text(&error));
    let mut book = lock(book);
    book.finish(id, outcome);
    Ok(book
        .get(id)
        .map_or(ProposalState::Applying, |(_, state)| state.clone()))
}

#[cfg(test)]
mod tests;
