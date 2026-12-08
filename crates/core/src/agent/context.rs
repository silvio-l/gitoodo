//! The first message of a question-card chat: what the human is asked and how the AI must reply.

use super::draft::{DRAFT_CLOSE, DRAFT_OPEN};
use crate::question::{Question, QuestionKind};
use crate::work_key::WorkItem;
use std::fmt::Write as _;

/// The question the chat is about. Built by the caller from the parsed card; no tokens, no forge
/// URLs, only what the human already sees.
#[derive(Debug, Clone)]
pub struct QuestionContext {
    /// `owner/name` of the repository.
    pub repo: String,
    /// Issue (`#N`) or pull/merge request (`!N`) the question was asked on.
    pub work: WorkItem,
    pub issue_title: String,
    pub question: Question,
    /// Language the AI answers in (a name such as "German"); `None` = the human's language.
    pub language: Option<String>,
}

const fn kind_hint(question: &Question) -> &'static str {
    match question.kind {
        QuestionKind::Single => {
            "single choice: the answer line is the number plus one key, e.g. `1b`"
        }
        QuestionKind::Multiple => {
            "multiple choice: the answer line is the number plus all chosen keys in alphabetical order, e.g. `1ac`"
        }
        QuestionKind::Yesno => {
            "yes/no: the answer line is the number, a space and `yes` or `no`, e.g. `2 yes`"
        }
        QuestionKind::Text => {
            "free text: the answer line is the number, a space and the text as a double-quoted JSON string, e.g. `3 \"Berlin\"`"
        }
    }
}

/// The instruction plus the question, sent as the first user message.
/// `append_summary`: the AI also writes a short summary of the discussion as free text.
#[must_use]
pub fn build_context(ctx: &QuestionContext, append_summary: bool) -> String {
    let q = &ctx.question;
    let mut out = String::new();
    let place = match ctx.work {
        WorkItem::Issue(number) => format!("issue #{number}"),
        WorkItem::Pull(number) => format!("pull request !{number}"),
    };
    let _ = writeln!(
        out,
        "You help a human decide one question that an agent asked in {place} \"{}\" of {}.",
        ctx.issue_title.trim(),
        ctx.repo
    );
    out.push_str(
        "Discuss it with the human, explain consequences and recommend. You cannot send, post or \
         change anything yourself; the human reviews and sends the answer.\n\n",
    );
    let _ = writeln!(
        out,
        "Question {} ({}):\n{}",
        q.number,
        kind_hint(q),
        q.text.trim()
    );
    if let Some(options) = &q.options {
        out.push_str("Options:\n");
        for option in options {
            let _ = write!(out, "- {}) {}", option.key, option.label);
            if let Some(consequence) = &option.consequence {
                let _ = write!(out, " - {consequence}");
            }
            out.push('\n');
        }
    }
    if !q.recommended.is_empty() {
        let _ = writeln!(
            out,
            "Recommended by the asking agent: {}",
            q.recommended.join(", ")
        );
    }
    let _ = write!(
        out,
        "\nWhen the human has decided or asks for a draft, write the answer draft in the answer \
         format of docs/question-format.md, wrapped exactly like this:\n{DRAFT_OPEN}\n<answer line>\n\n\
         <optional free text>\n{DRAFT_CLOSE}\nUse one draft per message; a later draft replaces an earlier one."
    );
    if append_summary {
        out.push_str(
            " After the blank line, add the free text: a short summary (two or three sentences) of \
             the reasoning discussed here.",
        );
    } else {
        out.push_str(" Leave the free text out.");
    }
    if let Some(language) = &ctx.language {
        let _ = write!(out, "\nReply to the human in {language}.");
    }
    out.push('\n');
    out
}
