//! A person's approval to replace a pull request's branch on the forge (#1644).
//!
//! A worker whose branch no longer contains the forge's branch (the forge has commits the worker
//! does not want to keep, for example after a rebase that drops them) cannot deliver it: a plain
//! push never overwrites commits on the forge. Gitoodo replaces the branch only after a person
//! approves it on the issue, and then itself (`gitoodo worker pr --replace`), never by sending
//! the person to a terminal.
//!
//! The approval is the answer to a question block whose `id` is [`APPROVAL_ID`] or starts with
//! `replace-branch-` (a later ask, a forward's `-f1`). Question 1 of that block decides, and only as
//! a yes/no question (#1651): `yes` approves, `no` refuses. A choice never approves, whatever
//! its options say, since a letter cannot tell which option is the replace when an agent wrote
//! them in another order; an answer to one refuses. The newest such answer counts, so a later
//! `no` withdraws an earlier `yes`. Trust follows the brief (`docs/security.md`): only a block in
//! a trusted comment counts, and only an answer of a trusted person that Gitoodo did not write.
//! A plain reply (`1 yes`) counts only when the approval block is the newest block before
//! it, so a reply meant for another question never approves a replace.
//!
//! The approval covers the forge state the person saw, not whatever the forge has later: the
//! approved block names the forge's head commit (7 to 64 hex characters in the context or in
//! question 1), and the replace goes ahead only while the forge's head is a commit
//! the approval names ([`Approval::names`]). Commits pushed after the answer were never shown to
//! the person, so they need a new approval.

use crate::answer::{Answer, parse_marker_answer, parse_plain_answer};
use crate::authorship::is_automated;
use crate::model::Comment;
use crate::question::{QuestionBlock, parse_questions};

/// The `id` of the question block whose answer approves replacing the forge's branch.
pub const APPROVAL_ID: &str = "replace-branch";

/// Whether `id` is an approval block's id: [`APPROVAL_ID`] itself or `replace-branch-…`.
#[must_use]
pub fn is_approval_id(id: &str) -> bool {
    id == APPROVAL_ID
        || id
            .strip_prefix(APPROVAL_ID)
            .is_some_and(|rest| rest.starts_with('-'))
}

/// The decision of `answers` on question 1: `yes` approves, `no` refuses, and so does any
/// choice (#1651: only the yes/no form approves); `None` when question 1 is not answered or
/// sent back for an explanation.
fn decision(answers: &[Answer]) -> Option<bool> {
    answers.iter().find_map(|answer| match answer {
        Answer::Yesno { number: 1, yes } => Some(*yes),
        Answer::Choice { number: 1, .. } => Some(false),
        _ => None,
    })
}

/// A person's approval to replace the forge's branch: who gave it and which commits the approved
/// block names (lowercase hex, 7 to 40 characters).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    /// The login of the person who approved.
    pub by: String,
    /// The commit ids the approved block names; the forge's head must be one of them.
    pub heads: Vec<String>,
}

impl Approval {
    /// Whether the approval names the commit `head` (a full or abbreviated id of at least 7
    /// characters that `head` starts with).
    #[must_use]
    pub fn names(&self, head: &str) -> bool {
        let head = head.trim().to_ascii_lowercase();
        self.heads.iter().any(|id| head.starts_with(id.as_str()))
    }
}

/// Shortest abbreviated commit id an approval may name.
const MIN_ID: usize = 7;
/// Length of a full SHA-256 commit id; SHA-1 ids are 40.
const MAX_ID: usize = 64;

/// The commit ids in what the person approved: the block's context and question 1. A word
/// counts when it is 7 to 64 hex characters.
fn named_heads(block: &QuestionBlock) -> Vec<String> {
    let mut texts: Vec<&str> = block.context.iter().map(String::as_str).collect();
    if let Some(question) = block.questions.iter().find(|q| q.number == 1) {
        texts.push(&question.text);
    }
    let mut heads: Vec<String> = Vec::new();
    for word in texts
        .iter()
        .flat_map(|t| t.split(|c: char| !c.is_ascii_alphanumeric()))
    {
        if (MIN_ID..=MAX_ID).contains(&word.len()) && word.chars().all(|c| c.is_ascii_hexdigit()) {
            let id = word.to_ascii_lowercase();
            if !heads.contains(&id) {
                heads.push(id);
            }
        }
    }
    heads
}

/// The approval in `comments` (oldest first): the person whose newest answer to an approval
/// block approves the replace, with the commits that block names; `None` without such an answer
/// or when the newest one refuses. `trusted` gets an author's login.
#[must_use]
pub fn approval(comments: &[Comment], trusted: &dyn Fn(&str) -> bool) -> Option<Approval> {
    newest_decision(comments, trusted, &is_approval_id).and_then(|(yes, by, block, _)| {
        yes.then(|| Approval {
            by,
            heads: named_heads(&block),
        })
    })
}

/// The newest decision of a trusted person on question 1 of a block whose id `is_id` accepts,
/// by the rules of [`approval`]: `yes`, the person's login and the block answered. Shared with
/// the approval of a test run (`crate::test_run`, #2083).
pub(crate) fn newest_decision(
    comments: &[Comment],
    trusted: &dyn Fn(&str) -> bool,
    is_id: &dyn Fn(&str) -> bool,
) -> Option<(bool, String, QuestionBlock, u64)> {
    let mut blocks: Vec<QuestionBlock> = Vec::new();
    let mut decided: Option<(bool, String, QuestionBlock, u64)> = None;
    for comment in comments {
        if !trusted(&comment.author) {
            continue;
        }
        if is_automated(&comment.body) {
            blocks.extend(parse_questions(&comment.body));
            continue;
        }
        let answered = match parse_marker_answer(&comment.body) {
            Some((id, answers)) => blocks
                .iter()
                .rev()
                .find(|b| b.id == id && is_id(&b.id))
                .map(|b| (b, answers)),
            None => blocks
                .last()
                .filter(|b| is_id(&b.id))
                .and_then(|b| parse_plain_answer(&comment.body, b).map(|answers| (b, answers))),
        };
        if let Some((block, answers)) = answered
            && let Some(yes) = decision(&answers)
        {
            decided = Some((yes, comment.author.clone(), block.clone(), comment.id));
        }
        // A person's comment may carry a block of their own (written by hand).
        blocks.extend(parse_questions(&comment.body));
    }
    decided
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
        crate::authorship::mark(&format!(
            "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"worker\" -->\n@silvio **silvio** \
             (answer like `1a`)\nThe forge's branch (head 0123abcd) has commits the rebased \
             branch drops.\n\
             1. How should the delivery go on?\n   \
             a) Worker replaces the branch – the forge's old commits go\n   \
             b) Keep the forge's commits – the worker merges them in\n   \
             Recommendation: a\n<!-- /gitoodo:questions -->"
        ))
    }

    fn yes_no(id: &str) -> String {
        yes_no_at(id, "4567cdef")
    }

    fn yes_no_at(id: &str, head: &str) -> String {
        crate::authorship::mark(&format!(
            "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"worker\" -->\n@silvio **silvio** \
             (answer like `1 yes`)\nThe forge's branch has commits the rebased branch drops.\n\
             1. May the worker replace the forge's branch at {head}? (yes/no)\n   \
             Recommendation: yes\n<!-- /gitoodo:questions -->"
        ))
    }

    fn answer(id: &str, line: &str) -> String {
        format!("<!-- gitoodo:answer v2 id=\"{id}\" -->\n{line}")
    }

    fn everyone(_: &str) -> bool {
        true
    }

    #[test]
    fn approval_ids_are_the_fixed_one_and_its_suffixes() {
        assert!(is_approval_id("replace-branch"));
        assert!(is_approval_id("replace-branch-f1"));
        assert!(is_approval_id("replace-branch-2"));
        assert!(!is_approval_id("replace-branches"));
        assert!(!is_approval_id("db-choice"));
    }

    #[test]
    fn only_a_persons_yes_approves() {
        let asked = comment(1, "gitoodo-worker", &yes_no(APPROVAL_ID));
        assert_eq!(approval(std::slice::from_ref(&asked), &everyone), None);
        let yes = comment(2, "silvio", &answer(APPROVAL_ID, "1 yes"));
        let approved = approval(&[asked.clone(), yes], &everyone);
        assert_eq!(approved.as_ref().map(|a| a.by.as_str()), Some("silvio"));
        assert_eq!(approved.map(|a| a.heads), Some(vec!["4567cdef".to_owned()]));
        let plain = comment(2, "silvio", "1 yes");
        assert!(approval(&[asked.clone(), plain], &everyone).is_some());
        let no = comment(2, "silvio", &answer(APPROVAL_ID, "1 no"));
        assert_eq!(approval(&[asked, no], &everyone), None);
    }

    #[test]
    fn a_choice_never_approves_whatever_its_options_say() {
        // #1651: the letter alone cannot tell which option is the replace.
        let asked = comment(1, "gitoodo-worker", &card(APPROVAL_ID));
        for reply in ["1a", "1b"] {
            let marked = comment(2, "silvio", &answer(APPROVAL_ID, reply));
            assert_eq!(approval(&[asked.clone(), marked], &everyone), None);
            let plain = comment(2, "silvio", reply);
            assert_eq!(approval(&[asked.clone(), plain], &everyone), None);
        }
        // Swapped options: "a" keeps the commits and must never read as a replace.
        let swapped = crate::authorship::mark(
            "<!-- gitoodo:questions v2 id=\"replace-branch\" kind=\"worker\" -->\n@silvio \
             **silvio**\n1. How should the delivery go on (head 0123abcd)?\n   \
             a) Keep the forge's commits\n   \
             b) Worker replaces the branch\n   \
             Recommendation: a\n<!-- /gitoodo:questions -->",
        );
        let asked = comment(1, "gitoodo-worker", &swapped);
        let a = comment(2, "silvio", &answer(APPROVAL_ID, "1a"));
        assert_eq!(approval(&[asked, a], &everyone), None);

        // A choice answered after a yes withdraws it.
        let first = comment(1, "gitoodo-worker", &yes_no(APPROVAL_ID));
        let yes = comment(2, "silvio", &answer(APPROVAL_ID, "1 yes"));
        let again = comment(3, "gitoodo-worker", &card("replace-branch-2"));
        let a = comment(4, "silvio", &answer("replace-branch-2", "1a"));
        assert_eq!(approval(&[first, yes, again, a], &everyone), None);
    }

    #[test]
    fn other_questions_untrusted_people_and_gitoodo_never_approve() {
        let asked = comment(1, "gitoodo-worker", &yes_no("db-choice"));
        let a = comment(2, "silvio", &answer("db-choice", "1 yes"));
        assert_eq!(approval(&[asked, a], &everyone), None);

        let asked = comment(1, "gitoodo-worker", &yes_no(APPROVAL_ID));
        let stranger = comment(2, "mallory", &answer(APPROVAL_ID, "1 yes"));
        let only_silvio = |login: &str| login != "mallory";
        assert_eq!(approval(&[asked.clone(), stranger], &only_silvio), None);
        // Gitoodo's own note is never a person's answer.
        let own = comment(2, "gitoodo-worker", &crate::authorship::mark("1 yes"));
        assert_eq!(approval(&[asked.clone(), own], &everyone), None);
        // A block from an untrusted comment is no approval block.
        let planted = comment(1, "mallory", &yes_no(APPROVAL_ID));
        let a = comment(2, "silvio", &answer(APPROVAL_ID, "1 yes"));
        assert_eq!(approval(&[planted, a], &only_silvio), None);
        // An answer before the question answers nothing.
        let early = comment(0, "silvio", &answer(APPROVAL_ID, "1 yes"));
        assert_eq!(approval(&[early, asked], &everyone), None);
    }

    #[test]
    fn a_plain_reply_counts_only_for_the_newest_block_and_the_newest_answer_wins() {
        let asked = comment(1, "gitoodo-worker", &yes_no(APPROVAL_ID));
        let other = comment(2, "gitoodo-worker", &yes_no("db-choice"));
        let plain = comment(3, "silvio", "1 yes");
        assert_eq!(approval(&[asked.clone(), other, plain], &everyone), None);

        let yes = comment(2, "silvio", &answer(APPROVAL_ID, "1 yes"));
        let again = comment(3, "gitoodo-worker", &yes_no("replace-branch-2"));
        let no = comment(4, "silvio", &answer("replace-branch-2", "1 no"));
        assert_eq!(
            approval(&[asked.clone(), yes.clone(), again.clone(), no], &everyone),
            None
        );
        assert!(approval(&[asked, yes, again], &everyone).is_some());
    }

    #[test]
    fn the_approval_covers_only_the_commits_its_block_names() {
        let asked = comment(1, "gitoodo-worker", &yes_no(APPROVAL_ID));
        let yes = comment(2, "silvio", &answer(APPROVAL_ID, "1 yes"));
        let approved = approval(&[asked, yes], &everyone).expect("approved");
        assert!(approved.names("4567cdef0123456789abcdef0123456789abcdef"));
        assert!(approved.names(" 4567CDEF89 "));
        assert!(!approved.names("89abcdef0123456789abcdef0123456789abcdef"));
        assert!(!approved.names("4567cde"));

        // The context names the commit; the person's note never counts.
        let block = crate::authorship::mark(
            "<!-- gitoodo:questions v2 id=\"replace-branch\" kind=\"worker\" -->\n@silvio \
             **silvio**\nThe forge has 89abcdef0 the rebased branch drops.\n\
             1. May the worker replace the branch? (yes/no)\n   \
             Recommendation: yes\n<!-- /gitoodo:questions -->",
        );
        let asked = comment(1, "gitoodo-worker", &block);
        let yes = comment(
            2,
            "silvio",
            &answer(APPROVAL_ID, "1 yes\nAlso 1111111aa please"),
        );
        let approved = approval(&[asked, yes], &everyone).expect("approved");
        assert_eq!(approved.heads, vec!["89abcdef0".to_owned()]);

        // A block that names no commit approves nothing that could be checked.
        let bare = crate::authorship::mark(
            "<!-- gitoodo:questions v2 id=\"replace-branch\" kind=\"worker\" -->\n@silvio \
             **silvio**\n1. May the worker replace the branch? (yes/no)\n   \
             Recommendation: yes\n<!-- /gitoodo:questions -->",
        );
        let asked = comment(1, "gitoodo-worker", &bare);
        let yes = comment(2, "silvio", &answer(APPROVAL_ID, "1 yes"));
        let approved = approval(&[asked, yes], &everyone).expect("approved");
        assert!(approved.heads.is_empty());
        assert!(!approved.names("4567cdef0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn a_later_ask_brings_its_own_commits() {
        let first = comment(1, "gitoodo-worker", &yes_no_at(APPROVAL_ID, "0123abcd"));
        let yes = comment(2, "silvio", &answer(APPROVAL_ID, "1 yes"));
        let again = comment(3, "gitoodo-worker", &yes_no("replace-branch-2"));
        let yes2 = comment(4, "silvio", &answer("replace-branch-2", "1 yes"));
        let approved = approval(&[first, yes, again, yes2], &everyone).expect("approved");
        assert_eq!(approved.heads, vec!["4567cdef".to_owned()]);
        assert!(!approved.names("0123abcd99"));
    }
}
