//! Forwarding a question card to another trusted person (#704).
//!
//! The asked person posts, from their own account, one comment with a new block per card: new
//! id, header `@<to>`, the same context, deadline, questions, options and recommendations, and a
//! visible line naming who forwarded it, and a forward marker per old card. Per
//! `docs/question-format.md` ("Forwarding") the old card is then answered for good: right away
//! the last comment after it is by the asked human, and the forward marker keeps it answered
//! once `<to>` replies. The new card is open until `<to>` comments. Gitoodo also assigns the
//! issue to `<to>`.
//!
//! Only trusted people can receive a question (spec 5.3: the configured logins, write access or
//! membership in the owning organisation), and nobody gets more than [`MAX_OPEN_PER_PERSON`]
//! open cards in a repo through a forward.

use crate::answer::{find_repo, forward_marker};
use crate::forge::ForgeAdapter;
use crate::forge::system_accounts::is_system_login;
use crate::model::{Comment, Issue, IssueKind, IssueQuery, Repo};
use crate::orchestration::intake::trusted_on_forge;
use crate::question::{BlockKind, QuestionBlock, parse_questions};
use crate::question_render::{render, spec_of};
use crate::sync::SnapshotError;
use crate::sync::questions::blocks_of;

/// Most open cards one person may hold in a repo before a forward to them is refused.
pub const MAX_OPEN_PER_PERSON: usize = 10;

/// Visible line of a forwarded comment when the app sent no own wording.
pub const DEFAULT_NOTE: &str = "Forwarded by {from}";

#[derive(Debug, thiserror::Error)]
pub enum ForwardError {
    /// No open card of the issue is addressed to the connected account (only worker cards
    /// addressed to me can be forwarded).
    #[error("there is no question addressed to you that can be forwarded")]
    Nothing,
    /// The target is no login.
    #[error("this is not a valid login")]
    InvalidLogin,
    /// The target is the asked person.
    #[error("the question is already addressed to this person")]
    SamePerson,
    /// The target is not trusted (spec 5.3).
    #[error("only people with write access or members of the organisation can receive questions")]
    NotTrusted,
    /// The target already holds `cap` open cards in this repo.
    #[error("this person already has {open} open questions in this repository")]
    Cap { open: usize, cap: usize },
    /// The forwarded block would break the format (should not happen for parsed cards).
    #[error("the question could not be forwarded: {0}")]
    Format(String),
    #[error("the forge request failed")]
    Forge(SnapshotError),
}

impl From<SnapshotError> for ForwardError {
    fn from(err: SnapshotError) -> Self {
        Self::Forge(err)
    }
}

impl ForwardError {
    /// Stable code for the app.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::InvalidLogin => "invalid_login",
            Self::SamePerson => "same_person",
            Self::NotTrusted => "not_trusted",
            Self::Cap { .. } => "cap",
            Self::Format(_) => "format",
            Self::Forge(_) => "forge",
        }
    }
}

/// What a forward did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Forwarded {
    pub comment: Comment,
    /// Logins now receiving the question.
    pub to: String,
    /// How many cards were forwarded.
    pub cards: usize,
    /// The issue is assigned to `to`; `false` when the forge refused the assignment (the
    /// question is forwarded anyway).
    pub assigned: bool,
}

/// The cards of an item that `me` can forward: open worker cards whose header names `me`.
/// Cards without an addressee would not count as answered after the forward (see the format),
/// and approval or clarification cards belong to the classifier.
#[must_use]
pub fn forwardable<'a>(blocks: &'a [QuestionBlock], me: &str) -> Vec<&'a QuestionBlock> {
    blocks
        .iter()
        .filter(|b| {
            b.kind == BlockKind::Worker
                && b.mention
                    .as_deref()
                    .is_some_and(|m| m.eq_ignore_ascii_case(me))
        })
        .collect()
}

/// A login as typed: trimmed, a leading `@` dropped; `None` when no forge accepts it.
#[must_use]
pub fn clean_login(text: &str) -> Option<String> {
    let login = text.trim().trim_start_matches('@');
    let ok = !login.is_empty()
        && login.chars().count() <= 255
        && !login.starts_with('-')
        && !login
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, ',' | '*' | '<' | '>'));
    ok.then(|| login.to_owned())
}

/// A new block id for `old` that no block of the issue uses: `<old>-f1`, `-f2`, … (cut so it
/// stays within 64 characters).
#[must_use]
pub fn next_id(old: &str, taken: &[String]) -> String {
    let base: String = old.chars().take(56).collect();
    (1..)
        .map(|n| format!("{base}-f{n}"))
        .find(|id| !taken.iter().any(|t| t == id))
        .unwrap_or_default()
}

/// Whether a person with `open` cards may receive another one.
#[must_use]
pub const fn cap_reached(open: usize, cap: usize) -> bool {
    open >= cap
}

/// The visible line: `note` with `{from}` replaced by `@<me>`, on one line and without HTML
/// comment markers, so it can neither hide nor fake a block.
#[must_use]
pub fn note_line(note: &str, me: &str) -> String {
    let template = if note.contains("{from}") {
        note
    } else {
        DEFAULT_NOTE
    };
    template
        .replace("<!--", "")
        .replace("-->", "")
        .replace("{from}", &format!("@{me}"))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The forward comment: the visible line, then per forwardable card its forward marker and the
/// new block.
///
/// # Errors
/// [`ForwardError::Nothing`] without a forwardable card, [`ForwardError::Format`] if a block
/// cannot be rendered again.
pub fn forward_comment(
    blocks: &[QuestionBlock],
    taken: &[String],
    me: &str,
    to: &str,
    note: &str,
) -> Result<(String, usize), ForwardError> {
    let cards = forwardable(blocks, me);
    if cards.is_empty() {
        return Err(ForwardError::Nothing);
    }
    let mut taken = taken.to_vec();
    let mut out = format!("{}\n\n", note_line(note, me));
    for card in &cards {
        let id = next_id(&card.id, &taken);
        // In the card's own language (#1535): a German card forwarded keeps its German hint.
        let rendered = render(&spec_of(card, &id, to)).map_err(ForwardError::Format)?;
        out.push_str(&forward_marker(&card.id));
        out.push('\n');
        out.push_str(&rendered);
        taken.push(id);
    }
    Ok((out, cards.len()))
}

/// Ids of every block in the issue body and its comments.
fn ids_of(issue: &Issue, comments: &[Comment]) -> Vec<String> {
    std::iter::once(issue.body.as_str())
        .chain(comments.iter().map(|c| c.body.as_str()))
        .flat_map(parse_questions)
        .map(|b| b.id)
        .collect()
}

/// Logins worth offering for a forward: the configured ones, then the issue's author,
/// assignees and commenters; each once (any case), without `me`, the `excluded` logins (the
/// user's other accounts and the worker accounts) and the forge's system accounts (#943). Trust
/// is checked separately.
#[must_use]
pub fn candidate_logins(
    configured: &[String],
    issue: &Issue,
    comments: &[Comment],
    me: &str,
    excluded: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let all = configured
        .iter()
        .chain(std::iter::once(&issue.author))
        .chain(&issue.assignees)
        .chain(comments.iter().map(|c| &c.author));
    for login in all {
        let Some(login) = clean_login(login) else {
            continue;
        };
        let left_out = login.eq_ignore_ascii_case(me)
            || excluded.iter().any(|e| e.eq_ignore_ascii_case(&login))
            || is_system_login(&login);
        if !left_out && !out.iter().any(|l| l.eq_ignore_ascii_case(&login)) {
            out.push(login);
        }
    }
    out
}

/// Whether `login` is trusted: listed in `configured` (the repo's human and the trusted
/// authors) or trusted by the forge.
pub async fn is_trusted(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    configured: &[String],
    login: &str,
) -> bool {
    configured.iter().any(|c| c.eq_ignore_ascii_case(login))
        || trusted_on_forge(adapter, repo, login).await
}

/// The trusted people a question of `repo#number` can be forwarded to (#704), from
/// [`candidate_logins`] over `suggested` (known teammates: routing targets, mapped chat
/// handles) and `configured` (trusted by configuration); never one of `excluded` or a system
/// account (#943).
///
/// # Errors
/// The snapshot's categories when the forge cannot be read.
pub async fn candidates(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    suggested: &[String],
    configured: &[String],
    excluded: &[String],
) -> Result<Vec<String>, ForwardError> {
    let found = find_repo(adapter, repo).await?;
    let (me, issue, comments) = read(adapter, &found, number, kind).await?;
    let known: Vec<String> = configured.iter().chain(suggested).cloned().collect();
    let mut out = Vec::new();
    for login in candidate_logins(&known, &issue, &comments, &me, excluded) {
        if is_trusted(adapter, &found, configured, &login).await {
            out.push(login);
        }
    }
    Ok(out)
}

async fn read(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    kind: IssueKind,
) -> Result<(String, Issue, Vec<Comment>), ForwardError> {
    let me = adapter.current_user().await;
    let issue = adapter.get_issue(repo, number, kind).await;
    let comments = adapter.list_comments(repo, number, kind).await;
    match (me, issue, comments) {
        (Ok(me), Ok(issue), Ok(comments)) => Ok((me.login, issue, comments)),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
            Err(SnapshotError::from_forge(e, adapter).await.into())
        }
    }
}

/// Open cards addressed to `login` in the repo's open items assigned to them, counted up to
/// `limit`.
///
/// # Errors
/// The snapshot's categories when the forge cannot be read.
pub async fn open_for(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    login: &str,
    limit: usize,
) -> Result<usize, ForwardError> {
    let query = IssueQuery {
        labels: Vec::new(),
        assignee: Some(login.to_owned()),
        kind: None,
    };
    let issues = match adapter.list_issues(repo, &query).await {
        Ok(issues) => issues,
        Err(e) => return Err(SnapshotError::from_forge(e, adapter).await.into()),
    };
    let mut open = 0;
    for issue in issues.iter().filter(|i| i.open) {
        if open >= limit {
            break;
        }
        let comments = match adapter.list_comments(repo, issue.number, issue.kind).await {
            Ok(comments) => comments,
            Err(e) => return Err(SnapshotError::from_forge(e, adapter).await.into()),
        };
        open += blocks_of(issue, &comments)
            .iter()
            .filter(|b| {
                b.mention
                    .as_deref()
                    .is_some_and(|m| m.eq_ignore_ascii_case(login))
            })
            .count();
    }
    Ok(open)
}

/// Forwards the open cards of `repo#number` addressed to the connected account to `to`.
/// `configured` are the logins trusted by configuration (the repo's human and the trusted
/// authors); `note` is the visible line with `{from}` for the forwarding login.
///
/// # Errors
/// See [`ForwardError`]; nothing is posted when a check fails.
pub async fn forward(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    to: &str,
    configured: &[String],
    note: &str,
) -> Result<Forwarded, ForwardError> {
    let to = clean_login(to).ok_or(ForwardError::InvalidLogin)?;
    let found = find_repo(adapter, repo).await?;
    let (me, issue, comments) = read(adapter, &found, number, kind).await?;
    if to.eq_ignore_ascii_case(&me) {
        return Err(ForwardError::SamePerson);
    }
    let open = blocks_of(&issue, &comments);
    if forwardable(&open, &me).is_empty() {
        return Err(ForwardError::Nothing);
    }
    if !is_trusted(adapter, &found, configured, &to).await {
        return Err(ForwardError::NotTrusted);
    }
    let held = open_for(adapter, &found, &to, MAX_OPEN_PER_PERSON).await?;
    if cap_reached(held, MAX_OPEN_PER_PERSON) {
        return Err(ForwardError::Cap {
            open: held,
            cap: MAX_OPEN_PER_PERSON,
        });
    }
    let (body, cards) = forward_comment(&open, &ids_of(&issue, &comments), &me, &to, note)?;
    let comment = match adapter.post_comment(&found, number, kind, &body).await {
        Ok(comment) => comment,
        Err(e) => return Err(SnapshotError::from_forge(e, adapter).await.into()),
    };
    let mut assignees: Vec<String> = issue
        .assignees
        .iter()
        .filter(|a| !a.eq_ignore_ascii_case(&me))
        .cloned()
        .collect();
    if !assignees.iter().any(|a| a.eq_ignore_ascii_case(&to)) {
        assignees.push(to.clone());
    }
    let assigned = match adapter
        .set_assignees(&found, number, kind, &assignees)
        .await
    {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(
                event = "forward_assign",
                result = "error",
                reason = error.category(),
                "forwarded question not assigned"
            );
            false
        }
    };
    tracing::info!(
        target: crate::logging::AUDIT_TARGET,
        event = "question_forwarded",
        repo,
        number,
        cards,
        "question forwarded"
    );
    Ok(Forwarded {
        comment,
        to,
        cards,
        assigned,
    })
}

#[cfg(test)]
mod tests;
