//! The phone's detail page (#2114): the item's text and its whole history, page by page, from
//! what the desktop's list already read ([`QuestionEntry::history`]). The phone never reaches the
//! forge; the op `item` only reads the desktop's read model.

use crate::model::Comment;
use crate::sync::QuestionEntry;
use serde::Serialize;

/// Most comments one page carries; "Show older" asks for the next one.
pub const PAGE_COMMENTS: usize = 20;

/// Most characters of one text the page sends: the detail view renders no more (`MAX_CHARS` in
/// `src/views/detail/markdown.ts`), the rest is one tap away on the forge.
pub const MAX_TEXT_CHARS: usize = 20_000;

/// Most bytes of comment text one page carries, so a page of long comments stays well inside a
/// relay frame (`MAX_FRAME_BYTES`); a page holds at least one comment all the same.
const PAGE_BYTES: usize = 256 * 1024;

/// One page of an item's history: the text (only on the first page), the comments oldest first,
/// and how many older ones the desktop still has before them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemPage {
    /// The issue or pull request text; `None` on a later page, where the phone has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Whether `body` was cut at [`MAX_TEXT_CHARS`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub body_cut: bool,
    pub comments: Vec<PageComment>,
    /// Comments of the history before this page; 0 when the page starts with the oldest kept.
    pub older: usize,
}

/// A comment as the page shows it: author, time, text (cut like the body) and its address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageComment {
    pub id: u64,
    pub author: String,
    pub body: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    pub html_url: String,
}

/// `text` cut at [`MAX_TEXT_CHARS`] characters, and whether it was.
fn cut(text: &str) -> (String, bool) {
    match text.char_indices().nth(MAX_TEXT_CHARS) {
        Some((end, _)) => (text[..end].to_owned(), true),
        None => (text.to_owned(), false),
    }
}

fn page_comment(comment: &Comment) -> PageComment {
    let (body, cut) = cut(&comment.body);
    PageComment {
        id: comment.id,
        author: comment.author.clone(),
        body,
        cut,
        created_at: comment.created_at,
        html_url: comment.html_url.clone(),
    }
}

/// The page of `entry`'s history that ends right before the comment `before` (the oldest one the
/// phone shows), or the newest page without it. A `before` the history no longer has ends the
/// page before the first newer comment, so a page never repeats what the phone shows.
#[must_use]
pub fn item_page(entry: &QuestionEntry, before: Option<u64>) -> ItemPage {
    // Before the history existed, or for an entry built without it, the recent comments stand in.
    let history: &[Comment] = if entry.history.is_empty() {
        &entry.comments
    } else {
        &entry.history
    };
    let end = before.map_or(history.len(), |id| {
        history
            .iter()
            .position(|c| c.id >= id)
            .unwrap_or(history.len())
    });
    let mut start = end;
    let mut bytes = 0;
    while start > 0 && end - start < PAGE_COMMENTS {
        let size = history[start - 1].body.len().min(MAX_TEXT_CHARS * 4);
        if end > start && bytes + size > PAGE_BYTES {
            break;
        }
        bytes += size;
        start -= 1;
    }
    let (body, body_cut) = if before.is_none() {
        let (body, was_cut) = cut(&entry.body);
        (Some(body), was_cut)
    } else {
        (None, false)
    };
    ItemPage {
        body,
        body_cut,
        comments: history[start..end].iter().map(page_comment).collect(),
        older: start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(id: u64, body: &str) -> Comment {
        Comment {
            id,
            author: format!("user{id}"),
            body: body.into(),
            created_at: time::OffsetDateTime::from_unix_timestamp(
                1_800_000_000 + i64::try_from(id).unwrap(),
            )
            .unwrap(),
            html_url: format!("https://forge.example/o/r/issues/7#issuecomment-{id}"),
        }
    }

    fn entry(history: Vec<Comment>) -> QuestionEntry {
        QuestionEntry {
            repo: "o/r".into(),
            number: 7,
            title: "T".into(),
            author: "alice".into(),
            url: "https://forge.example/o/r/issues/7".into(),
            last_commenter: "bob".into(),
            waiting_since: time::OffsetDateTime::UNIX_EPOCH,
            blocks: Vec::new(),
            kind: crate::model::IssueKind::Issue,
            body: "The **text**".into(),
            comments: history[history.len().saturating_sub(3)..].to_vec(),
            checklist: Vec::new(),
            history: history.into(),
        }
    }

    fn ids(page: &ItemPage) -> Vec<u64> {
        page.comments.iter().map(|c| c.id).collect()
    }

    #[test]
    fn the_first_page_has_the_text_and_the_newest_comments_and_says_how_many_are_older() {
        let item = entry((1..=45).map(|id| comment(id, "hi")).collect());
        let first = item_page(&item, None);
        assert_eq!(first.body.as_deref(), Some("The **text**"));
        assert_eq!(ids(&first), (26..=45).collect::<Vec<_>>());
        assert_eq!(first.older, 25);
        let second = item_page(&item, Some(26));
        assert_eq!(second.body, None);
        assert_eq!(ids(&second), (6..=25).collect::<Vec<_>>());
        let last = item_page(&item, Some(6));
        assert_eq!(ids(&last), (1..=5).collect::<Vec<_>>());
        assert_eq!(last.older, 0);
        assert!(item_page(&item, Some(1)).comments.is_empty());
    }

    #[test]
    fn a_comment_gone_from_the_history_ends_the_page_before_the_next_newer_one() {
        let item = entry(
            [1, 2, 4, 5]
                .into_iter()
                .map(|id| comment(id, "x"))
                .collect(),
        );
        assert_eq!(ids(&item_page(&item, Some(3))), [1, 2]);
        // Newer than everything: the whole history.
        assert_eq!(ids(&item_page(&item, Some(99))), [1, 2, 4, 5]);
    }

    #[test]
    fn long_texts_are_cut_and_a_page_of_long_comments_stays_small() {
        let long = "ä".repeat(MAX_TEXT_CHARS + 5);
        let mut item = entry((1..=20).map(|id| comment(id, &long)).collect());
        item.body.clone_from(&long);
        let page = item_page(&item, None);
        assert!(page.body_cut);
        assert_eq!(
            page.body.as_deref().map(|b| b.chars().count()),
            Some(MAX_TEXT_CHARS)
        );
        assert!(
            page.comments
                .iter()
                .all(|c| c.cut && c.body.chars().count() == MAX_TEXT_CHARS)
        );
        let bytes: usize = page.comments.iter().map(|c| c.body.len()).sum();
        assert!(bytes <= PAGE_BYTES, "{bytes}");
        assert!(page.comments.len() < 20 && !page.comments.is_empty());
        assert_eq!(page.older + page.comments.len(), 20);
        // One comment larger than a page still comes.
        let huge = entry(vec![comment(1, &"x".repeat(PAGE_BYTES * 2))]);
        assert_eq!(ids(&item_page(&huge, None)), [1]);
    }

    #[test]
    fn an_entry_without_history_shows_its_recent_comments_and_the_json_names_only_what_is_set() {
        let mut item = entry((1..=3).map(|id| comment(id, "x")).collect());
        item.history = Default::default();
        let page = item_page(&item, None);
        assert_eq!(ids(&page), [1, 2, 3]);
        let json = serde_json::to_value(&page).unwrap();
        assert_eq!(json["older"], 0);
        assert!(json.get("body_cut").is_none());
        assert!(json["comments"][0].get("cut").is_none());
        assert_eq!(json["comments"][0]["created_at"], "2027-01-15T08:00:01Z");
        // The history stays out of the item the window and the phone's list get.
        let listed = serde_json::to_value(entry(vec![comment(1, "x")])).unwrap();
        assert!(listed.get("history").is_none());
    }
}
