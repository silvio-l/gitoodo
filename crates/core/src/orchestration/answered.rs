//! The human's answer to the newest question, resolved for the agent that goes on.
//!
//! An answer like `1a 2b 3a` only means something next to the question it answers. A worker that
//! resumes after a question must never map letters to options itself: a clipped question block
//! left one with only question 1 readable, so it asked the same thing again instead of going on.
//! This section spells out every question of the answered block with all its options and, next to
//! each, what the human chose, and it is never cut: callers put it outside their size budgets and
//! shorten older text instead.
//!
//! Trust follows the brief (`docs/security.md`, release-gate review H1): only a block in a
//! trusted comment counts, and only an answer by a trusted person that Gitoodo did not write.

use crate::answer::{Answer, marker_answer_note, parse_marker_answer, parse_plain_answer};
use crate::model::Comment;
use crate::question::{Question, QuestionBlock, QuestionOption, parse_questions, strip_fences};
use std::fmt::Write as _;

/// The newest question block of a trusted comment and the newest trusted answer to it.
struct Found<'a> {
    block: QuestionBlock,
    answer: &'a Comment,
    answers: Vec<Answer>,
    note: Option<String>,
}

/// The note of a plain reply: everything after its answer line.
fn plain_note(body: &str) -> Option<String> {
    let text = strip_fences(body);
    let mut lines = text.lines().skip_while(|l| {
        let l = l.trim();
        l.is_empty() || l.starts_with('>')
    });
    lines.next()?;
    let rest = lines.collect::<Vec<_>>().join("\n");
    let rest = rest.trim();
    (!rest.is_empty()).then(|| rest.to_owned())
}

fn find<'a>(comments: &'a [Comment], trusted: &dyn Fn(&str) -> bool) -> Option<Found<'a>> {
    let (at, block) = comments.iter().enumerate().rev().find_map(|(at, c)| {
        if !trusted(&c.author) {
            return None;
        }
        parse_questions(&c.body).pop().map(|block| (at, block))
    })?;
    let (answer, answers, note) = comments[at + 1..].iter().rev().find_map(|c| {
        if !trusted(&c.author) || crate::authorship::is_automated(&c.body) {
            return None;
        }
        match parse_marker_answer(&c.body) {
            Some((id, answers)) if id == block.id => {
                Some((c, answers, marker_answer_note(&c.body)))
            }
            Some(_) => None,
            None => parse_plain_answer(&c.body, &block).map(|a| (c, a, plain_note(&c.body))),
        }
    })?;
    Some(Found {
        block,
        answer,
        answers,
        note,
    })
}

fn option_text(option: &QuestionOption) -> String {
    match option.consequence.as_deref().map(str::trim) {
        Some(consequence) if !consequence.is_empty() => {
            format!("{}) {} – {consequence}", option.key, option.label.trim())
        }
        _ => format!("{}) {}", option.key, option.label.trim()),
    }
}

/// What the human chose for `question`, spelled out.
fn chosen(question: &Question, answer: Option<&Answer>) -> String {
    let options = question.options.as_deref().unwrap_or_default();
    match answer {
        None => "not answered".to_owned(),
        Some(Answer::Choice { keys, .. }) => {
            let picked: Vec<String> = keys
                .iter()
                .map(|key| {
                    options
                        .iter()
                        .find(|o| o.key.eq_ignore_ascii_case(key))
                        .map_or_else(|| format!("{key}) (unknown option)"), option_text)
                })
                .collect();
            if picked.len() == 1 {
                format!("chose {}", picked[0])
            } else {
                format!("chose {}", picked.join("; and "))
            }
        }
        Some(Answer::Yesno { yes, .. }) => if *yes { "yes" } else { "no" }.to_owned(),
        Some(Answer::Text { text, .. }) => format!("wrote \"{}\"", text.trim()),
        Some(Answer::Explain { note, .. }) => match note.as_deref().map(str::trim) {
            Some(note) if !note.is_empty() => {
                format!("sent back for a better explanation: \"{note}\"")
            }
            _ => "sent back for a better explanation".to_owned(),
        },
        Some(Answer::Other { text, .. }) => format!(
            "none of the options; the human's own answer, binding: do this instead of any option: \"{}\"",
            text.trim()
        ),
    }
}

fn number_of(answer: &Answer) -> usize {
    match answer {
        Answer::Choice { number, .. }
        | Answer::Yesno { number, .. }
        | Answer::Text { number, .. }
        | Answer::Explain { number, .. }
        | Answer::Other { number, .. } => *number,
    }
}

/// The section on the human's answer to the newest question block in `comments`, resolved:
/// every question with all its options and what was chosen for it. `None` when the newest block
/// is not answered yet. Never cut; `trusted` gets the author's login.
#[must_use]
pub fn answered_section(comments: &[Comment], trusted: &dyn Fn(&str) -> bool) -> Option<String> {
    let found = find(comments, trusted)?;
    let at = found
        .answer
        .created_at
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    let mut out = format!(
        "## The human answered your question `{id}` ({author}, {at})\nGitoodo read the answer \
         against the question; this is every question of it with all its options and what the \
         human chose. Go on from these choices; do not ask them again.\n",
        id = found.block.id,
        author = found.answer.author,
    );
    if !found.block.context.is_empty() {
        let _ = writeln!(out, "\nContext of the question:");
        for line in &found.block.context {
            let _ = writeln!(out, "{line}");
        }
    }
    for question in &found.block.questions {
        let _ = writeln!(
            out,
            "\nQuestion {}: {}",
            question.number,
            question.text.trim()
        );
        for option in question.options.as_deref().unwrap_or_default() {
            let _ = writeln!(out, "  {}", option_text(option));
        }
        let answer = found
            .answers
            .iter()
            .find(|a| number_of(a) == question.number);
        let _ = writeln!(
            out,
            "  Answer to question {}: {}",
            question.number,
            chosen(question, answer)
        );
    }
    if let Some(note) = &found.note {
        let _ = write!(
            out,
            "\nThe human's note with the answer:\n{}\n",
            note.trim()
        );
    }
    Some(out.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::brief::{Untrusted, worker_brief};
    use time::OffsetDateTime;

    fn comment(id: u64, author: &str, body: &str) -> Comment {
        Comment {
            id,
            author: author.into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    /// A three-question card well over the brief's per-comment limit, as a worker writes it.
    fn card() -> String {
        let context = "The ticket change is pushed and every local gate is green. ".repeat(16);
        format!(
            "<!-- gitoodo:questions v2 id=\"ask-7\" kind=\"worker\" -->\n@silvio **silvio** \
             (answer e.g. `1a` or `2 yes`)\n{context}\n\
             1. How should the required live call run for this change?\n   \
             a) After the next preview – the pull request merges after its checks\n   \
             b) Free the second desktop – I test before the merge myself\n   \
             c) You test – you make the call and note the result\n   \
             Recommendation: a\n\
             2. Should relay admission stay open without configuration?\n   \
             a) Keep it open – existing hosts keep their relay\n   \
             b) Closed by default – without a device list there is no relay\n   \
             Recommendation: a\n\
             3. Should old clients with bearer tickets be refused by default?\n   \
             a) Yes, refused – safe out of the box\n   \
             b) No, allowed – old clients keep working\n   \
             Recommendation: a\n\
             <!-- /gitoodo:questions -->"
        )
    }

    fn thread(answer: &str) -> Vec<Comment> {
        vec![comment(1, "bot", &card()), comment(2, "silvio", answer)]
    }

    fn everyone(_: &str) -> bool {
        true
    }

    fn assert_resolved(text: &str) {
        for part in [
            "Question 1: How should the required live call run for this change?",
            "a) After the next preview – the pull request merges after its checks",
            "c) You test – you make the call and note the result",
            "Answer to question 1: chose a) After the next preview",
            "Question 2: Should relay admission stay open without configuration?",
            "a) Keep it open – existing hosts keep their relay",
            "Answer to question 2: chose b) Closed by default – without a device list there is no relay",
            "Question 3: Should old clients with bearer tickets be refused by default?",
            "b) No, allowed – old clients keep working",
            "Answer to question 3: chose a) Yes, refused – safe out of the box",
        ] {
            assert!(text.contains(part), "missing {part:?} in:\n{text}");
        }
    }

    /// A three-question answer `1a 2b 3a` once reached the next worker with only question 1
    /// readable (the card was cut). Every question, every option and the choice for each now
    /// reach the brief whole, resolved, however long the card is.
    #[test]
    fn a_three_question_answer_reaches_the_brief_whole_and_resolved() {
        let comments = thread(
            "<!-- gitoodo:answer v2 id=\"ask-7\" -->\n1a 2b 3a\n\nAlso run the next preview \
             right away.",
        );
        assert!(
            card().chars().count() > 1_500,
            "the card must exceed the old cut"
        );
        let section = answered_section(&comments, &everyone).expect("answered");
        assert_resolved(&section);
        assert!(section.contains("`ask-7`"), "{section}");
        assert!(section.contains("Also run the next preview right away."));

        let brief = worker_brief("The body", &comments, &everyone, Untrusted::Omit);
        assert_resolved(&brief);
        assert!(!brief.contains("[...cut]"), "{brief}");
        // The raw card in the discussion is whole as well.
        assert!(brief.contains("3. Should old clients with bearer tickets be refused by default?"));
        assert!(brief.find("The human answered") < brief.find("## Issue body"));

        // The resolver gets the same brief and keeps it whole, even behind a long screen.
        let facts = crate::resolver::ResolverFacts {
            number: 7,
            repo: "o/r".into(),
            title: "Bind the tickets".into(),
            branch: "gitoodo/7".into(),
            base: "main".into(),
            stall: None,
            host: None,
            stalled_agent: None,
            tail: "line of output\n".repeat(2_000),
            conflicts: Vec::new(),
            remote: false,
        };
        let prompt = crate::resolver::prompt(&facts, &brief);
        assert_resolved(&prompt);
        assert!(prompt.contains("Never end your turn without one."));
    }

    /// A plain reply typed on the forge is resolved the same way; a long discussion after it never
    /// pushes the resolved answer out of the brief.
    #[test]
    fn a_plain_reply_is_resolved_and_survives_a_long_discussion() {
        let mut comments = thread("1a 2b 3a");
        for i in 0..30 {
            comments.push(comment(10 + i, "silvio", &"more words ".repeat(200)));
        }
        let brief = worker_brief("The body", &comments, &everyone, Untrusted::Omit);
        assert_resolved(&brief);
    }

    /// "None of these fits" (#1200) reaches the brief as the binding answer, not as a request to
    /// explain the question again.
    #[test]
    fn an_own_answer_reaches_the_brief_as_binding() {
        let comments = thread(
            "<!-- gitoodo:answer v2 id=\"ask-7\" -->\n1 other \"Run it on the test lab first\" 2a 3a",
        );
        let brief = worker_brief("The body", &comments, &everyone, Untrusted::Omit);
        assert!(
            brief.contains(
                "Answer to question 1: none of the options; the human's own answer, binding: do \
                 this instead of any option: \"Run it on the test lab first\""
            ),
            "{brief}"
        );
        assert!(!brief.contains("did not understand"), "{brief}");
    }

    /// Unanswered questions are named as such; an unanswered newest card has no section, and
    /// neither has an answer by someone untrusted or a card by someone untrusted.
    #[test]
    fn partial_missing_and_untrusted_answers() {
        let section = answered_section(&thread("1a"), &everyone).expect("answered");
        assert!(
            section.contains("Answer to question 2: not answered"),
            "{section}"
        );
        assert!(
            section.contains("Answer to question 3: not answered"),
            "{section}"
        );

        assert!(answered_section(&[comment(1, "bot", &card())], &everyone).is_none());
        let only_bot = |login: &str| login == "bot";
        assert!(answered_section(&thread("1a 2b 3a"), &only_bot).is_none());
        let only_human = |login: &str| login == "silvio";
        assert!(answered_section(&thread("1a 2b 3a"), &only_human).is_none());
        // An answer to another block does not count.
        let other = thread("<!-- gitoodo:answer v2 id=\"other\" -->\n1a");
        assert!(answered_section(&other, &everyone).is_none());
    }
}
