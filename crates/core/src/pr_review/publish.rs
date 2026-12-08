//! The review's result on the forge: line comments for new findings (one review where the forge
//! has them), answers and resolved threads for findings the new state no longer has, one summary
//! on the conversation that every later review edits, and the status check on the head commit.
//! Where a line comment cannot go (the forge refuses the line, or has none) the finding stands
//! in the summary with its place.
//!
//! [`worker_items`] turns the important findings into review feedback items
//! ([`crate::review_feedback`]): the worker answers them like a reviewer's points, in their
//! thread where the forge has one.

use super::findings::{Finding, Reconciled};
use super::report::{self, StatusOf, Summary};
use super::{STATUS_CONTEXT, Severity};
use crate::forge::review::{CommitStatus, LineNote, ReviewItem, ReviewKind};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{IssueKind, Repo};
use std::collections::BTreeSet;

/// A forge error for the log: its category, never a body that might echo a token.
fn redacted(err: &ForgeError) -> String {
    match err {
        ForgeError::Rejected { status, .. } => format!("rejected ({status})"),
        other => other.category().to_owned(),
    }
}

/// Sets the review's status check on `sha`; a refusal is logged, never fatal.
pub async fn set_status(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    sha: &str,
    (outcome, locale): (StatusOf<'_>, Locale),
    target_url: &str,
) {
    let (state, description) = report::status(outcome, locale);
    let status = CommitStatus {
        context: STATUS_CONTEXT.to_owned(),
        state,
        description,
        target_url: target_url.to_owned(),
    };
    if let Err(err) = adapter.set_commit_status(repo, sha, &status).await {
        tracing::info!(event = "review.status_failed", repo = %repo.full_name, error = %redacted(&err), "the review's status check was not set");
    }
}

/// What publishing did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Published {
    pub summary: Option<u64>,
    pub summary_url: String,
    /// Who wrote the summary (the connected account).
    pub author: String,
    /// New findings that went on their line.
    pub placed: usize,
    /// Threads of resolved findings that were resolved on the forge.
    pub resolved: usize,
}

/// What is published.
pub struct Publish<'a> {
    pub repo: &'a Repo,
    pub pull: u64,
    pub head: &'a str,
    pub base: &'a str,
    pub level: super::Level,
    pub cut: bool,
    pub locale: Locale,
    /// The summary comment of the last review, edited instead of a new one.
    pub summary: Option<u64>,
    /// Important findings the worker had: an answer says where they still stand.
    pub handed: &'a BTreeSet<String>,
    /// What this review used, for the summary (#2386).
    pub usage: Option<&'a super::store::Usage>,
}

/// The review's own comment items on the pull request, by finding id.
fn own_items(items: &[ReviewItem]) -> Vec<(String, &ReviewItem)> {
    items
        .iter()
        .filter(|i| !i.reply)
        .filter_map(|i| report::finding_of(&i.body).map(|id| (id, i)))
        .collect()
}

fn item_of<'a>(own: &'a [(String, &'a ReviewItem)], id: &str) -> Option<&'a ReviewItem> {
    own.iter().find(|(f, _)| f == id).map(|(_, i)| *i)
}

/// Publishes `result` for `p`; `result`'s findings that found no line are marked so.
pub async fn publish(
    adapter: &dyn ForgeAdapter,
    p: &Publish<'_>,
    result: &mut Reconciled,
) -> Published {
    let mut out = Published::default();
    let new: Vec<usize> = result
        .findings
        .iter()
        .enumerate()
        .filter(|(_, f)| f.inline && result.new.contains(&f.id))
        .map(|(i, _)| i)
        .collect();
    if !new.is_empty() {
        let notes: Vec<LineNote> = new
            .iter()
            .map(|&i| {
                let f = &result.findings[i];
                LineNote {
                    path: f.path.clone(),
                    line: f.end_line.or(f.line).unwrap_or(1),
                    start_line: f.end_line.and(f.line),
                    body: report::line_comment(f, p.locale),
                }
            })
            .collect();
        let body = report::review_body(notes.len(), p.locale);
        let placed = match adapter
            .post_line_review(p.repo, p.pull, p.head, &body, &notes)
            .await
        {
            Ok(placed) => placed,
            Err(err) => {
                tracing::info!(event = "review.lines_failed", repo = %p.repo.full_name, pull = p.pull, error = %redacted(&err), "the review's line comments were not posted; the summary lists them");
                vec![false; notes.len()]
            }
        };
        for (&i, ok) in new
            .iter()
            .zip(placed.iter().chain(std::iter::repeat(&false)))
        {
            if *ok {
                out.placed += 1;
            } else {
                result.findings[i].inline = false;
            }
        }
    }
    let wants_threads =
        !result.resolved.is_empty() || result.findings.iter().any(|f| p.handed.contains(&f.id));
    let items = if wants_threads {
        adapter
            .review_feedback(p.repo, p.pull)
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let own = own_items(&items);
    for finding in &result.resolved {
        let Some(item) = item_of(&own, &finding.id) else {
            continue;
        };
        if item.thread.is_some() && !item.resolved {
            let reply = report::resolved_reply(p.head, p.locale);
            if let Err(err) = adapter.reply_review(p.repo, p.pull, item, &reply).await {
                tracing::info!(event = "review.reply_failed", pull = p.pull, error = %redacted(&err), "the resolved finding got no answer");
            }
        }
        if item.resolvable && !item.resolved {
            match adapter.resolve_review(p.repo, p.pull, item).await {
                Ok(true) => out.resolved += 1,
                Ok(false) => {}
                Err(err) => {
                    tracing::info!(event = "review.resolve_failed", pull = p.pull, error = %redacted(&err), "the resolved finding's thread stays open");
                }
            }
        }
    }
    for finding in result.findings.iter().filter(|f| p.handed.contains(&f.id)) {
        if let Some(item) = item_of(&own, &finding.id).filter(|i| i.thread.is_some()) {
            let reply = report::still_there(p.head, p.locale);
            if let Err(err) = adapter.reply_review(p.repo, p.pull, item, &reply).await {
                tracing::info!(event = "review.reply_failed", pull = p.pull, error = %redacted(&err), "the remaining finding got no answer");
            }
        }
    }
    let text = report::summary(&Summary {
        level: p.level,
        findings: &result.findings,
        resolved: &result.resolved,
        cut: p.cut,
        base: p.base,
        head: p.head,
        locale: p.locale,
        usage: p.usage,
    });
    let mut edited = false;
    if let Some(id) = p.summary {
        match adapter
            .edit_comment(p.repo, p.pull, IssueKind::Pull, id, &text)
            .await
        {
            Ok(()) => {
                out.summary = Some(id);
                edited = true;
            }
            Err(err) => {
                tracing::info!(event = "review.summary_edit_failed", pull = p.pull, error = %redacted(&err), "the earlier summary was not edited; a new one follows");
            }
        }
    }
    if !edited {
        match adapter
            .post_comment(p.repo, p.pull, IssueKind::Pull, &text)
            .await
        {
            Ok(comment) => {
                out.summary = Some(comment.id);
                out.summary_url = comment.html_url;
                out.author = comment.author;
            }
            Err(err) => {
                tracing::warn!(event = "review.summary_failed", pull = p.pull, error = %redacted(&err), "the review's summary was not posted");
            }
        }
    }
    out
}

/// The review feedback items for the worker of the important `findings`: the review's own line
/// comment where it is on the forge (the worker's answer goes in its thread), else an item that
/// is answered on the conversation. `author` is who the review writes as; `url` the summary.
#[must_use]
pub fn worker_items(
    findings: &[&Finding],
    forge_items: &[ReviewItem],
    (author, url): (&str, &str),
    locale: Locale,
    now: time::OffsetDateTime,
) -> Vec<ReviewItem> {
    let own = own_items(forge_items);
    let t = super::texts::texts(locale);
    findings
        .iter()
        .filter(|f| f.severity == Severity::Important)
        .map(|f| {
            let body = format!("[{}] {}\n\n{}", t.important, f.title, f.detail)
                .trim_end()
                .to_owned();
            match item_of(&own, &f.id) {
                Some(item) => ReviewItem {
                    body,
                    ..item.clone()
                },
                None => ReviewItem {
                    id: format!("finding:{}", f.id),
                    kind: ReviewKind::Comment,
                    author: author.to_owned(),
                    body,
                    path: Some(f.path.clone()),
                    line: f.end_line.or(f.line),
                    start_line: f.end_line.and(f.line),
                    url: url.to_owned(),
                    created_at: now,
                    thread: None,
                    resolvable: false,
                    resolved: false,
                    reply: false,
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr_review::Lens;
    use time::OffsetDateTime;

    fn finding(id: &str, severity: Severity) -> Finding {
        Finding {
            id: id.into(),
            path: "src/a.rs".into(),
            line: Some(12),
            end_line: None,
            severity,
            title: format!("title {id}"),
            detail: "detail".into(),
            lenses: [Lens::Logic].into(),
            inline: true,
        }
    }

    #[test]
    fn worker_items_answer_in_the_thread_or_on_the_conversation() {
        let posted = ReviewItem {
            id: "line:55".into(),
            kind: ReviewKind::Line,
            author: "bot".into(),
            body: report::line_comment(&finding("aa", Severity::Important), Locale::En),
            path: Some("src/a.rs".into()),
            line: Some(12),
            start_line: None,
            url: "https://forge/line55".into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            thread: Some("55".into()),
            resolvable: true,
            resolved: false,
            reply: false,
        };
        let important = finding("aa", Severity::Important);
        let elsewhere = finding("bb", Severity::Important);
        let note = finding("cc", Severity::Note);
        let items = worker_items(
            &[&important, &elsewhere, &note],
            &[posted],
            ("bot", "https://forge/summary"),
            Locale::De,
            OffsetDateTime::UNIX_EPOCH,
        );
        assert_eq!(items.len(), 2, "notes never go to the worker");
        assert_eq!(items[0].id, "line:55");
        assert_eq!(items[0].thread.as_deref(), Some("55"));
        assert!(items[0].body.starts_with("[Wichtig] title aa"));
        assert!(
            !items[0].body.contains("gitoodo:"),
            "no machine marker in the brief"
        );
        assert_eq!(items[1].id, "finding:bb");
        assert_eq!(items[1].url, "https://forge/summary");
        assert_eq!(items[1].line, Some(12));
    }
}
