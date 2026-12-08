//! Review feedback on a pull or merge request (#1567): reviews that ask for changes, line comments
//! and comments on the conversation, read from each forge into one shape. The dispatcher hands the
//! open ones of trusted people to the worker (`crate::review_feedback`) and answers them on the
//! forge after the next push.
//!
//! The forges differ: GitHub and GitLab answer a line comment in its thread and can resolve the
//! thread; Forgejo and Gitea have no API to answer or resolve a line thread, so the answer goes on
//! the conversation with a link to the thread. A review summary or a conversation comment is
//! answered on the conversation everywhere.
//!
//! The parsers below take the forges' JSON as it comes (`serde_json::Value`), so a field a forge
//! leaves out only leaves the item without it.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;

/// What a review item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewKind {
    /// A review that asks for changes (its summary text, possibly empty).
    ChangesRequested,
    /// A comment on a line or line range of the diff.
    Line,
    /// A comment on the conversation, or a review summary without a verdict.
    Comment,
}

/// One review item of a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewItem {
    /// Unique per pull request and stable across reads: `review:<id>`, `line:<id>`,
    /// `comment:<id>` or `note:<id>` (GitLab), `changes:<login>` (GitLab's reviewer state).
    pub id: String,
    pub kind: ReviewKind,
    pub author: String,
    pub body: String,
    /// The file of a line comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The (last) line of a line comment in the new file, else in the old one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    /// The first line of a multi-line comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u64>,
    /// The web page of the item.
    #[serde(default)]
    pub url: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// Where an answer goes in the item's thread: GitHub the thread's first comment id, GitLab
    /// the discussion id. `None` where answers go on the conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// Whether the forge can resolve the thread (GitHub line threads, resolvable GitLab
    /// discussions).
    #[serde(default)]
    pub resolvable: bool,
    /// Already resolved on the forge.
    #[serde(default)]
    pub resolved: bool,
    /// A reply inside a thread (GitHub `in_reply_to_id`, a later note of a GitLab discussion).
    #[serde(default)]
    pub reply: bool,
}

/// One line comment of the review Gitoodo posts itself (#2134, [`crate::pr_review`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineNote {
    pub path: String,
    /// The (last) line in the new file; it must be a line the diff shows.
    pub line: u64,
    /// The first line of a comment over several lines.
    pub start_line: Option<u64>,
    pub body: String,
}

/// A status check Gitoodo sets on a commit (#2134).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitStatus {
    /// Its name, e.g. [`crate::pr_review::STATUS_CONTEXT`].
    pub context: String,
    pub state: crate::pr_review::report::StatusState,
    /// One line; the forges cut longer ones.
    pub description: String,
    /// Where it links to (the review's summary); empty for none.
    pub target_url: String,
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn login(value: &Value, user: &str, key: &str) -> String {
    value[user][key].as_str().unwrap_or_default().to_owned()
}

fn time_of(value: &Value, keys: &[&str]) -> Option<OffsetDateTime> {
    keys.iter().find_map(|key| {
        value[*key].as_str().and_then(|t| {
            OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339).ok()
        })
    })
}

fn positive(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().map(i64::unsigned_abs))
        .filter(|n| *n > 0)
}

fn id_of(value: &Value) -> Option<String> {
    value["id"]
        .as_u64()
        .map(|id| id.to_string())
        .or_else(|| value["id"].as_str().map(str::to_owned))
}

/// A review's summary as an item: one that asks for changes always, a comment-only review with
/// text; approvals, pending and dismissed reviews never.
fn review_item(review: &Value, changes: &str, commented: &str) -> Option<ReviewItem> {
    let state = review["state"].as_str().unwrap_or_default();
    let body = text(review, "body");
    let kind = if state.eq_ignore_ascii_case(changes) {
        ReviewKind::ChangesRequested
    } else if state.eq_ignore_ascii_case(commented) && !body.trim().is_empty() {
        ReviewKind::Comment
    } else {
        return None;
    };
    if review["dismissed"].as_bool() == Some(true) {
        return None;
    }
    Some(ReviewItem {
        id: format!("review:{}", id_of(review)?),
        kind,
        author: login(review, "user", "login"),
        body,
        path: None,
        line: None,
        start_line: None,
        url: text(review, "html_url"),
        created_at: time_of(review, &["submitted_at", "created_at", "updated_at"])?,
        thread: None,
        resolvable: false,
        resolved: false,
        reply: false,
    })
}

/// Latest deciding review per reviewer: keeps reviewers whose latest review is `APPROVED`
/// (skipping dismissed and non-deciding reviews). Keeps `stale` reviews on Forgejo/Gitea so
/// [`crate::approvals::count`] can decide expiration from the diff fingerprint instead of blindly
/// dropping rebase approvals (#2135).
#[must_use]
pub fn approved_reviews(reviews: &[Value]) -> Vec<crate::approvals::ForgeApproval> {
    let mut latest: Vec<(String, Option<crate::approvals::ForgeApproval>)> = Vec::new();
    for review in reviews {
        if review["dismissed"].as_bool() == Some(true) {
            continue;
        }
        let author = login(review, "user", "login");
        if author.is_empty() {
            continue;
        }
        let state = review["state"].as_str().unwrap_or_default();
        let entry = if state.eq_ignore_ascii_case("APPROVED") {
            Some(crate::approvals::ForgeApproval {
                login: author.clone(),
                commit_id: text(review, "commit_id"),
                id: id_of(review).unwrap_or_default(),
            })
        } else if state.eq_ignore_ascii_case("REQUEST_CHANGES")
            || state.eq_ignore_ascii_case("CHANGES_REQUESTED")
        {
            None
        } else {
            continue;
        };
        if let Some(slot) = latest
            .iter_mut()
            .find(|(u, _)| u.eq_ignore_ascii_case(&author))
        {
            slot.1 = entry;
        } else {
            latest.push((author, entry));
        }
    }
    latest.into_iter().filter_map(|(_, a)| a).collect()
}

/// Counts added and removed lines inside a unified diff chunk (used for GitLab MR diffs).
#[must_use]
pub fn diff_line_counts(diff: &str) -> (u64, u64) {
    let mut added = 0u64;
    let mut removed = 0u64;
    for line in diff.lines() {
        if line.starts_with('+') && !line.starts_with("+++ ") {
            added += 1;
        } else if line.starts_with('-') && !line.starts_with("--- ") {
            removed += 1;
        }
    }
    (added, removed)
}

/// A conversation comment as an item.
#[must_use]
pub fn conversation_item(comment: &crate::model::Comment) -> ReviewItem {
    ReviewItem {
        id: format!("comment:{}", comment.id),
        kind: ReviewKind::Comment,
        author: comment.author.clone(),
        body: comment.body.clone(),
        path: None,
        line: None,
        start_line: None,
        url: comment.html_url.clone(),
        created_at: comment.created_at,
        thread: None,
        resolvable: false,
        resolved: false,
        reply: false,
    }
}

/// GitHub: `GET …/pulls/{n}/reviews`, `GET …/pulls/{n}/comments` and the conversation comments.
#[must_use]
pub fn from_github(
    reviews: &[Value],
    line_comments: &[Value],
    conversation: &[crate::model::Comment],
) -> Vec<ReviewItem> {
    let mut items: Vec<ReviewItem> = reviews
        .iter()
        .filter_map(|r| review_item(r, "CHANGES_REQUESTED", "COMMENTED"))
        .collect();
    for comment in line_comments {
        let (Some(id), Some(created_at)) = (id_of(comment), time_of(comment, &["created_at"]))
        else {
            continue;
        };
        let root = comment["in_reply_to_id"]
            .as_u64()
            .map_or_else(|| id.clone(), |r| r.to_string());
        items.push(ReviewItem {
            reply: root != id,
            id: format!("line:{id}"),
            kind: ReviewKind::Line,
            author: login(comment, "user", "login"),
            body: text(comment, "body"),
            path: comment["path"].as_str().map(str::to_owned),
            line: positive(&comment["line"]).or_else(|| positive(&comment["original_line"])),
            start_line: positive(&comment["start_line"]),
            url: text(comment, "html_url"),
            created_at,
            thread: Some(root),
            resolvable: true,
            resolved: false,
        });
    }
    items.extend(conversation.iter().map(conversation_item));
    sorted(items)
}

/// Forgejo and Gitea: `GET …/pulls/{n}/reviews`, the comments of each review
/// (`GET …/pulls/{n}/reviews/{id}/comments`, as `(review, comments)`) and the conversation.
#[must_use]
pub fn from_gitea(
    reviews: &[Value],
    review_comments: &[(u64, Vec<Value>)],
    conversation: &[crate::model::Comment],
) -> Vec<ReviewItem> {
    let mut items: Vec<ReviewItem> = reviews
        .iter()
        .filter_map(|r| review_item(r, "REQUEST_CHANGES", "COMMENT"))
        .collect();
    for (_, comments) in review_comments {
        for comment in comments {
            let (Some(id), Some(created_at)) = (id_of(comment), time_of(comment, &["created_at"]))
            else {
                continue;
            };
            // `position` is the line in the new file, `original_position` the one in the old.
            let line =
                positive(&comment["position"]).or_else(|| positive(&comment["original_position"]));
            items.push(ReviewItem {
                id: format!("line:{id}"),
                kind: ReviewKind::Line,
                author: login(comment, "user", "login"),
                body: text(comment, "body"),
                path: comment["path"].as_str().map(str::to_owned),
                line,
                start_line: None,
                url: text(comment, "html_url"),
                created_at,
                thread: None,
                resolvable: false,
                resolved: !comment["resolver"].is_null(),
                reply: false,
            });
        }
    }
    items.extend(conversation.iter().map(conversation_item));
    sorted(items)
}

/// GitLab: `GET …/merge_requests/{iid}/discussions`, the reviewers
/// (`GET …/merge_requests/{iid}/reviewers`, GitLab 17 and later; empty before) and the merge
/// request's web page.
#[must_use]
pub fn from_gitlab(discussions: &[Value], reviewers: &[Value], mr_url: &str) -> Vec<ReviewItem> {
    let mut items = Vec::new();
    for reviewer in reviewers {
        if reviewer["state"].as_str() != Some("requested_changes") {
            continue;
        }
        let name = login(reviewer, "user", "username");
        if name.is_empty() {
            continue;
        }
        items.push(ReviewItem {
            id: format!("changes:{name}"),
            kind: ReviewKind::ChangesRequested,
            author: name,
            body: String::new(),
            path: None,
            line: None,
            start_line: None,
            url: mr_url.to_owned(),
            created_at: time_of(reviewer, &["created_at"]).unwrap_or(OffsetDateTime::UNIX_EPOCH),
            thread: None,
            resolvable: false,
            resolved: false,
            reply: false,
        });
    }
    for discussion in discussions {
        let Some(thread) = id_of(discussion) else {
            continue;
        };
        let notes = discussion["notes"].as_array().cloned().unwrap_or_default();
        for (index, note) in notes.iter().enumerate() {
            if note["system"].as_bool() == Some(true) {
                continue;
            }
            let (Some(id), Some(created_at)) = (id_of(note), time_of(note, &["created_at"])) else {
                continue;
            };
            let position = &note["position"];
            let path = position["new_path"]
                .as_str()
                .or_else(|| position["old_path"].as_str())
                .map(str::to_owned);
            let line = positive(&position["new_line"]).or_else(|| positive(&position["old_line"]));
            let start = &position["line_range"]["start"];
            let start_line = positive(&start["new_line"])
                .or_else(|| positive(&start["old_line"]))
                .filter(|s| Some(*s) != line);
            let resolvable = note["resolvable"].as_bool() == Some(true);
            items.push(ReviewItem {
                id: format!("note:{id}"),
                kind: if path.is_some() {
                    ReviewKind::Line
                } else {
                    ReviewKind::Comment
                },
                author: login(note, "author", "username"),
                body: text(note, "body"),
                path,
                line,
                start_line,
                url: format!("{mr_url}#note_{id}"),
                created_at,
                thread: Some(thread.clone()),
                resolvable,
                resolved: note["resolved"].as_bool() == Some(true),
                reply: index > 0,
            });
        }
    }
    sorted(items)
}

fn sorted(mut items: Vec<ReviewItem>) -> Vec<ReviewItem> {
    items.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
    items
}

/// Where an item sits, for a reply on the conversation: `` `path:line` `` or the review.
#[must_use]
pub fn place(item: &ReviewItem) -> String {
    match (&item.path, item.start_line, item.line) {
        (Some(path), Some(start), Some(end)) => format!("`{path}:{start}-{end}`"),
        (Some(path), _, Some(line)) => format!("`{path}:{line}`"),
        (Some(path), _, None) => format!("`{path}`"),
        _ => match item.kind {
            ReviewKind::ChangesRequested => "review".to_owned(),
            _ => "comment".to_owned(),
        },
    }
}

/// The answer to `item` when it goes on the conversation (no thread to answer in): names the
/// person, where and links the item, so the answer reads in context.
#[must_use]
pub fn conversation_reply(item: &ReviewItem, text: &str) -> String {
    let link = if item.url.is_empty() {
        place(item)
    } else {
        format!("[{}]({})", place(item), item.url)
    };
    format!("@{} {link}\n\n{}", item.author, text.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(t: &str) -> OffsetDateTime {
        OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339).unwrap()
    }

    #[test]
    fn github_reads_change_requests_line_threads_and_the_conversation() {
        let reviews = [
            json!({"id": 1, "user": {"login": "rita"}, "state": "CHANGES_REQUESTED", "body": "Please fix",
                   "html_url": "https://gh/r1", "submitted_at": "2026-01-01T10:00:00Z"}),
            json!({"id": 2, "user": {"login": "rita"}, "state": "APPROVED", "body": "ok",
                   "submitted_at": "2026-01-01T11:00:00Z"}),
            json!({"id": 3, "user": {"login": "rita"}, "state": "COMMENTED", "body": "",
                   "submitted_at": "2026-01-01T11:00:00Z"}),
        ];
        let lines = [
            json!({"id": 10, "user": {"login": "rita"}, "body": "rename", "path": "src/a.rs",
                   "line": 12, "start_line": 10, "html_url": "https://gh/c10",
                   "created_at": "2026-01-01T10:00:01Z"}),
            json!({"id": 11, "in_reply_to_id": 10, "user": {"login": "max"}, "body": "agree",
                   "path": "src/a.rs", "line": null, "original_line": 12,
                   "created_at": "2026-01-01T10:00:02Z"}),
        ];
        let items = from_github(&reviews, &lines, &[]);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["review:1", "line:10", "line:11"]);
        assert_eq!(items[0].kind, ReviewKind::ChangesRequested);
        assert_eq!(items[1].path.as_deref(), Some("src/a.rs"));
        assert_eq!((items[1].start_line, items[1].line), (Some(10), Some(12)));
        assert_eq!(items[1].thread.as_deref(), Some("10"));
        assert!(items[1].resolvable && !items[1].reply);
        assert_eq!(items[2].thread.as_deref(), Some("10"));
        assert_eq!(items[2].line, Some(12));
        assert!(items[2].reply);
        assert_eq!(place(&items[1]), "`src/a.rs:10-12`");
    }

    #[test]
    fn gitea_reads_review_comments_and_skips_approvals() {
        let reviews = [
            json!({"id": 5, "user": {"login": "rita"}, "state": "REQUEST_CHANGES", "body": "",
                   "html_url": "https://fj/r5", "submitted_at": "2026-01-01T10:00:00Z"}),
            json!({"id": 6, "user": {"login": "rita"}, "state": "APPROVED", "body": "fine",
                   "submitted_at": "2026-01-02T10:00:00Z"}),
        ];
        let comments = vec![(
            5,
            vec![
                json!({"id": 50, "user": {"login": "rita"}, "body": "typo", "path": "a.md",
                       "position": 3, "original_position": 0, "created_at": "2026-01-01T10:00:00Z",
                       "html_url": "https://fj/c50", "resolver": null}),
                json!({"id": 51, "user": {"login": "rita"}, "body": "old line", "path": "b.md",
                       "position": 0, "original_position": 7, "created_at": "2026-01-01T10:00:00Z",
                       "resolver": {"login": "rita"}}),
            ],
        )];
        let conversation = [crate::model::Comment {
            id: 9,
            author: "max".into(),
            body: "also this".into(),
            created_at: at("2026-01-03T10:00:00Z"),
            html_url: "https://fj/i9".into(),
        }];
        let items = from_gitea(&reviews, &comments, &conversation);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["line:50", "line:51", "review:5", "comment:9"]);
        assert_eq!(items[0].line, Some(3));
        assert_eq!(items[1].line, Some(7));
        assert!(items[1].resolved && !items[0].resolved);
        assert!(items.iter().all(|i| i.thread.is_none() && !i.resolvable));
    }

    #[test]
    fn gitlab_reads_discussions_with_positions_and_change_requests() {
        let discussions = [
            json!({"id": "d1", "individual_note": false, "notes": [
                {"id": 100, "author": {"username": "rita"}, "body": "split this",
                 "created_at": "2026-01-01T10:00:00Z", "system": false, "resolvable": true,
                 "resolved": false, "position": {"new_path": "src/b.rs", "new_line": 40,
                 "line_range": {"start": {"new_line": 38}, "end": {"new_line": 40}}}},
                {"id": 101, "author": {"username": "max"}, "body": "+1",
                 "created_at": "2026-01-01T10:05:00Z", "system": false, "resolvable": true,
                 "resolved": false, "position": {"new_path": "src/b.rs", "new_line": 40}}
            ]}),
            json!({"id": "d2", "individual_note": true, "notes": [
                {"id": 102, "author": {"username": "rita"}, "body": "changed the title",
                 "created_at": "2026-01-01T09:00:00Z", "system": true}
            ]}),
        ];
        let reviewers = [
            json!({"user": {"username": "rita"}, "state": "requested_changes"}),
            json!({"user": {"username": "max"}, "state": "reviewed"}),
        ];
        let items = from_gitlab(
            &discussions,
            &reviewers,
            "https://gl/o/r/-/merge_requests/3",
        );
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["changes:rita", "note:100", "note:101"]);
        let first = &items[1];
        assert_eq!(first.kind, ReviewKind::Line);
        assert_eq!((first.start_line, first.line), (Some(38), Some(40)));
        assert_eq!(first.thread.as_deref(), Some("d1"));
        assert_eq!(first.url, "https://gl/o/r/-/merge_requests/3#note_100");
        assert!(first.resolvable && !first.reply && items[2].reply);
    }

    #[test]
    fn a_reply_on_the_conversation_names_the_person_and_links_the_place() {
        let item = ReviewItem {
            id: "line:50".into(),
            kind: ReviewKind::Line,
            author: "rita".into(),
            body: "typo".into(),
            path: Some("a.md".into()),
            line: Some(3),
            start_line: None,
            url: "https://fj/c50".into(),
            created_at: at("2026-01-01T10:00:00Z"),
            thread: None,
            resolvable: false,
            resolved: false,
            reply: false,
        };
        assert_eq!(
            conversation_reply(&item, " Fixed in abc. "),
            "@rita [`a.md:3`](https://fj/c50)\n\nFixed in abc."
        );
    }
}
