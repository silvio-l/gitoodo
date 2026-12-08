//! The answer draft in the agent's output. The agent wraps the draft in a marker pair:
//!
//! ```text
//! <!-- gitoodo:draft -->
//! 1b
//!
//! Optional free text (Markdown).
//! <!-- /gitoodo:draft -->
//! ```
//!
//! The first non-empty line is the answer line of `docs/question-format.md` ("Answer comment"),
//! the rest is the free text. The last complete marker pair of a message wins, so the agent may
//! revise its draft. The app only shows the draft; the human sends the answer.

use serde::Serialize;

pub const DRAFT_OPEN: &str = "<!-- gitoodo:draft -->";
pub const DRAFT_CLOSE: &str = "<!-- /gitoodo:draft -->";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnswerDraft {
    /// Answer line, e.g. `1b` or `2 yes`.
    pub answer_line: String,
    /// Free text after the answer line; empty when there is none.
    pub free_text: String,
}

/// The last complete, non-empty draft in `text`.
#[must_use]
pub fn parse_draft(text: &str) -> Option<AnswerDraft> {
    let mut found = None;
    let mut rest = text;
    while let Some(start) = rest.find(DRAFT_OPEN) {
        let after = &rest[start + DRAFT_OPEN.len()..];
        let Some(end) = after.find(DRAFT_CLOSE) else {
            break;
        };
        if let Some(draft) = split(&after[..end]) {
            found = Some(draft);
        }
        rest = &after[end + DRAFT_CLOSE.len()..];
    }
    found
}

fn split(body: &str) -> Option<AnswerDraft> {
    let body = body.trim();
    let (line, free) = body.split_once('\n').unwrap_or((body, ""));
    let line = line.trim();
    (!line.is_empty()).then(|| AnswerDraft {
        answer_line: line.to_owned(),
        free_text: free.trim().to_owned(),
    })
}
