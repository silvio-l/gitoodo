//! A worker's question whose cause is gone leaves the person's list (#1605).
//!
//! A worker that cannot finish asks (`gitoodo ask`) and its run ends. When a later run delivers
//! the issue anyway (it adopted the open pull request, or the blocker went away), the question
//! still sat on the issue, and the person was asked to decide something that no longer needed a
//! decision. Once the delivery stands, Gitoodo withdraws every worker question on the issue that
//! nobody answered: it replaces the card in its own comment with a short note, so no reader (the
//! app, the skill, a person on the forge) sees an open question any more.
//!
//! Only cards Gitoodo posted itself (a `worker` block in a comment of the acting account) are
//! touched, and only while nobody answered: any later comment of a person, an answer marker or a
//! forward of the card leaves it as it is.
//!
//! The withdrawal edits only the comment; the issue's `needs-human` stays with the writer, which
//! alone changes labels. Its label sync ends a wait whose questions were all withdrawn by a
//! delivery that still stands ([`delivered_wait`], #2537).

use crate::answer::forwarded_ids;
use crate::authorship::{AUTO_MARKER, is_automated};
use crate::forge::ForgeAdapter;
use crate::model::{Comment, Repo};
use crate::question::{BlockKind, Origin, parse_questions};

/// The reason a delivery gives for withdrawing the questions it made obsolete.
#[must_use]
pub fn delivered_reason(pull: u64) -> String {
    format!("the work is delivered in pull request #{pull}")
}

/// The comments of `comments` (oldest first) that carry a worker card of `own` (the acting
/// account) nobody answered: no comment of a person after it and no forward of the card.
#[must_use]
pub fn open_worker_questions<'a>(comments: &'a [Comment], own: &str) -> Vec<&'a Comment> {
    comments
        .iter()
        .enumerate()
        .filter(|(_, c)| c.author.eq_ignore_ascii_case(own) && is_automated(&c.body))
        .filter(|(_, c)| {
            parse_questions(&c.body)
                .iter()
                .any(|b| b.kind == BlockKind::Worker && b.origin != Origin::Unmarked)
        })
        .filter(|(index, c)| {
            let ids: Vec<String> = parse_questions(&c.body).into_iter().map(|b| b.id).collect();
            !comments[index + 1..].iter().any(|later| {
                !is_automated(&later.body)
                    || forwarded_ids(&later.body).iter().any(|id| ids.contains(id))
            })
        })
        .map(|(_, c)| c)
        .collect()
}

/// How a withdrawn card's comment begins ([`withdrawn_body`]).
const WITHDRAWN: &str = "gitoodo: A question here was withdrawn because its cause is gone:";

/// Whether `body` is a withdrawn card's comment ([`withdrawn_body`]).
#[must_use]
pub fn is_withdrawn(body: &str) -> bool {
    body.trim_start().starts_with(WITHDRAWN) && is_automated(body)
}

/// The pull request a withdrawn card's comment names as the delivery that made the question
/// obsolete ([`delivered_reason`]); `None` for another reason or another comment.
#[must_use]
pub fn withdrawn_pull(body: &str) -> Option<u64> {
    let rest = body.trim_start().strip_prefix(WITHDRAWN)?;
    let rest = rest
        .trim_start()
        .strip_prefix("the work is delivered in pull request #")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The delivery that ended the wait of an issue (#2537): when the newest withdrawn card's comment
/// in `comments` (oldest first) names a delivered pull request and nothing came after it but the
/// resolver's note, that pull request. Any later comment (a person's, a new question, a worker's
/// lease, another notice) may stand for a new wait, so it keeps the wait. Whether no other card is
/// still open and whether the pull request still stands, the caller checks.
#[must_use]
pub fn delivered_wait(comments: &[Comment]) -> Option<u64> {
    let at = comments.iter().rposition(|c| is_withdrawn(&c.body))?;
    let after_only_notes = comments[at + 1..]
        .iter()
        .all(|c| is_automated(&c.body) && crate::resolver::is_note(&c.body));
    after_only_notes
        .then(|| withdrawn_pull(&comments[at].body))
        .flatten()
}

/// What a withdrawn card's comment says instead: no card, no question, only why it went.
#[must_use]
pub fn withdrawn_body(reason: &str) -> String {
    let reason: String = reason
        .trim()
        .trim_end_matches('.')
        .chars()
        .take(300)
        .collect::<String>()
        .replace("<!--", "&lt;!--");
    format!("{WITHDRAWN} {reason}. Nothing to answer.\n\n{AUTO_MARKER}")
}

/// Withdraws every open worker card on work item `item` of `repo` ([`open_worker_questions`] of
/// the acting account) with `reason`. Best effort: a forge that cannot be read or edited leaves
/// the cards as they are. Returns how many were withdrawn.
pub async fn retract_open_worker_questions_for(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    item: crate::work_key::WorkItem,
    reason: &str,
) -> usize {
    let Ok(own) = adapter.current_user().await else {
        return 0;
    };
    let Ok(comments) = adapter
        .list_comments(repo, item.number(), item.kind())
        .await
    else {
        return 0;
    };
    let body = withdrawn_body(reason);
    let mut withdrawn = 0;
    for comment in open_worker_questions(&comments, &own.login) {
        if adapter
            .edit_comment(repo, item.number(), item.kind(), comment.id, &body)
            .await
            .is_ok()
        {
            withdrawn += 1;
        }
    }
    withdrawn
}

/// Withdraws every open worker card on issue `number` of `repo`.
pub async fn retract_open_worker_questions(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    reason: &str,
) -> usize {
    retract_open_worker_questions_for(
        adapter,
        repo,
        crate::work_key::WorkItem::Issue(number),
        reason,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(id: u64, author: &str, body: &str) -> Comment {
        Comment {
            id,
            author: author.into(),
            body: body.into(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    fn card(id: &str) -> String {
        format!(
            "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"worker\" -->\n@silvio **silvio** (answer \
             like `1a`)\nThe pull request cannot be opened.\n1. How should the delivery go on?\n   \
             a) Take the open one – it is reviewed\n   b) Open anew – the old one closes\n   \
             Recommendation: a\n<!-- /gitoodo:questions -->"
        )
    }

    #[test]
    fn only_an_unanswered_worker_card_of_the_own_account_is_open() {
        let lease = crate::authorship::mark("Gitoodo is working on it");
        let comments = vec![
            comment(1, "bot", &card("ask-1")),
            comment(2, "bot", &lease),
            comment(3, "someone", &card("ask-2")),
        ];
        let open: Vec<u64> = open_worker_questions(&comments, "bot")
            .iter()
            .map(|c| c.id)
            .collect();
        // A status note after the card does not answer it; another account's card is not ours.
        assert_eq!(open, vec![1]);
    }

    #[test]
    fn an_answer_a_person_or_a_forward_keeps_the_card() {
        let answered = vec![
            comment(1, "bot", &card("ask-1")),
            comment(2, "silvio", "<!-- gitoodo:answer v2 id=\"ask-1\" -->\n1a"),
        ];
        assert!(open_worker_questions(&answered, "bot").is_empty());
        let remark = vec![
            comment(1, "bot", &card("ask-1")),
            comment(2, "silvio", "Look at the other pull request."),
        ];
        assert!(open_worker_questions(&remark, "bot").is_empty());
        let forwarded = vec![
            comment(1, "bot", &card("ask-1")),
            comment(2, "bot", &crate::answer::forward_marker("ask-1")),
        ];
        assert!(open_worker_questions(&forwarded, "bot").is_empty());
    }

    #[test]
    fn approval_cards_are_never_withdrawn() {
        let approval = card("intake-1").replace("kind=\"worker\"", "kind=\"approval\"");
        let comments = vec![comment(1, "bot", &approval)];
        assert!(open_worker_questions(&comments, "bot").is_empty());
    }

    #[test]
    fn the_withdrawn_comment_is_no_question_and_says_why() {
        let body = withdrawn_body(&delivered_reason(2080));
        assert!(parse_questions(&body).is_empty(), "{body}");
        assert!(is_automated(&body));
        assert!(body.contains("pull request #2080"), "{body}");
        // Foreign text cannot open a marker.
        assert!(!withdrawn_body("x <!-- gitoodo:questions").contains("<!-- gitoodo:questions"));
        assert!(is_withdrawn(&body));
        assert_eq!(withdrawn_pull(&body), Some(2080));
        assert_eq!(withdrawn_pull(&withdrawn_body("the blocker is gone")), None);
    }

    #[test]
    fn a_withdrawal_ends_the_wait_only_while_nothing_but_the_resolver_followed() {
        let withdrawn = withdrawn_body(&delivered_reason(2560));
        let resolver_note = crate::authorship::mark(
            "<details><summary>gitoodo: resolved</summary></details>\n\n<!-- gitoodo:resolver \
             run=r-1 -->",
        );
        let lease = crate::authorship::mark("<!-- gitoodo:lease v1 {} -->\nWorking on it");
        let base = vec![comment(1, "bot", &lease), comment(2, "bot", &withdrawn)];
        assert_eq!(delivered_wait(&base), Some(2560));
        let mut with_note = base.clone();
        with_note.push(comment(3, "bot", &resolver_note));
        assert_eq!(delivered_wait(&with_note), Some(2560));
        // A person wrote, a new run started or a new question came: the wait may be new.
        for later in [
            comment(3, "silvio", "Why is this still waiting?"),
            comment(3, "bot", &lease),
            comment(3, "bot", &card("ask-2")),
        ] {
            let mut comments = with_note.clone();
            comments.push(later);
            assert_eq!(delivered_wait(&comments), None);
        }
        // Without any withdrawal there is nothing to end.
        assert_eq!(delivered_wait(&[comment(1, "bot", &card("ask-1"))]), None);
    }
}
