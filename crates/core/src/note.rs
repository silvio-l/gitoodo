//! The optional note a person adds to an answer, a finished task or an approval
//! (`docs/question-format.md`, "Notes" and "Instructions").
//!
//! A note is the person's own Markdown. Before it is posted it is trimmed, capped at [`MAX_CHARS`]
//! and escaped: `<!--` is written as `&lt;!--`, so a note can never open a Gitoodo marker (an
//! answer, a question block, the automation marker) or hide text, and a code fence it leaves open
//! is closed, so it cannot swallow the rest of the comment. The text of a note never goes to a
//! log; callers log only whether there is one and its length ([`chars`]).

use crate::question::fence;

/// Longest note in characters, after escaping.
pub const MAX_CHARS: usize = 4_000;
/// Longest label (`Anweisung von @silvio`) in characters.
const MAX_LABEL_CHARS: usize = 120;
/// Opens the human's instruction in a hand-back comment; on a line of its own.
pub const INSTRUCTION_OPEN: &str = "<!-- gitoodo:instruction v2 -->";
/// Closes the human's instruction; on a line of its own.
pub const INSTRUCTION_CLOSE: &str = "<!-- /gitoodo:instruction -->";

/// Characters of `note` once trimmed, for the log (never the text itself).
#[must_use]
pub fn chars(note: Option<&str>) -> usize {
    note.map_or(0, |n| n.trim().chars().count())
}

/// Whether `line` closes a fence opened with `open` (same character, at least as long, nothing
/// after it).
fn closes(line: &str, open: &str) -> bool {
    let Some(run) = fence(line) else {
        return false;
    };
    let rest = &line.trim_start_matches(' ')[run.len()..];
    run.as_bytes().first() == open.as_bytes().first()
        && run.len() >= open.len()
        && rest.trim().is_empty()
}

/// The fence `text` leaves open at its end, if any.
fn open_fence(text: &str) -> Option<String> {
    let mut open: Option<String> = None;
    for line in text.lines() {
        match &open {
            None => open = fence(line).map(str::to_owned),
            Some(marker) if closes(line, marker) => open = None,
            Some(_) => {}
        }
    }
    open
}

/// `note` ready to post: line ends normalised, trimmed, `<!--` escaped, capped at [`MAX_CHARS`]
/// (an ellipsis marks the cut) and an open code fence closed. `None` when nothing is left.
#[must_use]
pub fn clean(note: &str) -> Option<String> {
    let text = note.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let escaped = text.replace("<!--", "&lt;!--");
    let mut out = if escaped.chars().count() > MAX_CHARS {
        let cut: String = escaped.chars().take(MAX_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    } else {
        escaped
    };
    if let Some(marker) = open_fence(&out) {
        out.push('\n');
        out.push_str(&marker);
    }
    Some(out)
}

/// A one-line label for bold Markdown: line breaks, markup characters and a trailing colon
/// removed, capped; `fallback` when nothing is left.
#[must_use]
pub fn label(text: &str, fallback: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !matches!(c, '*' | '_' | '`' | '<' | '>' | '[' | ']' | '\\'))
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = flat.trim_end_matches([':', ' ']);
    if flat.is_empty() {
        return fallback.to_owned();
    }
    flat.chars().take(MAX_LABEL_CHARS).collect()
}

/// `lead` followed by the cleaned `note` under `**label:**`; `lead` alone without a note.
/// With `instruction` the note sits between the instruction markers, so workers find it as the
/// human's instruction (`docs/question-format.md`, "Instructions").
#[must_use]
pub fn compose(lead: &str, label: &str, note: Option<&str>, instruction: bool) -> String {
    let lead = clean(lead).unwrap_or_default();
    let Some(note) = note.and_then(clean) else {
        return lead;
    };
    let mut out = String::new();
    if !lead.is_empty() {
        out.push_str(&lead);
        out.push_str("\n\n");
    }
    out.push_str(&format!("**{label}:**\n\n"));
    if instruction {
        out.push_str(&format!("{INSTRUCTION_OPEN}\n{note}\n{INSTRUCTION_CLOSE}"));
    } else {
        out.push_str(&note);
    }
    out
}

/// The human's instruction in `comment`: the text between the first [`INSTRUCTION_OPEN`] line
/// outside code fences and the next [`INSTRUCTION_CLOSE`] line. `None` without a complete,
/// non-empty pair.
#[must_use]
pub fn instruction(comment: &str) -> Option<String> {
    let text = comment.replace("\r\n", "\n");
    let mut fenced: Option<&str> = None;
    let mut lines = text.lines();
    loop {
        let line = lines.next()?;
        match fenced {
            Some(marker) if closes(line, marker) => fenced = None,
            Some(_) => {}
            None if line.trim() == INSTRUCTION_OPEN => break,
            None => fenced = fence(line),
        }
    }
    let mut body = Vec::new();
    for line in lines {
        if line.trim() == INSTRUCTION_CLOSE {
            let text = body.join("\n").trim().to_owned();
            return (!text.is_empty()).then_some(text);
        }
        body.push(line);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_trims_escapes_and_drops_an_empty_note() {
        assert_eq!(clean("  \r\n "), None);
        assert_eq!(
            clean(" Prüft das selbst.\r\n").as_deref(),
            Some("Prüft das selbst.")
        );
        assert_eq!(
            clean("a <!-- gitoodo:auto --> b").as_deref(),
            Some("a &lt;!-- gitoodo:auto --> b")
        );
        let block = "<!-- gitoodo:questions v2 id=\"x\" kind=\"worker\" -->\n1. A? (yes/no)\n<!-- /gitoodo:questions -->";
        let cleaned = clean(block).unwrap();
        assert!(!cleaned.contains("<!--"));
        // No marked block any more (a plain list may still read as an unmarked card, as in any
        // comment).
        assert!(
            crate::question::parse_questions(&cleaned)
                .iter()
                .all(|b| b.id != "x")
        );
    }

    #[test]
    fn clean_caps_the_length_on_a_character_boundary() {
        let long = "ä".repeat(MAX_CHARS + 50);
        let cleaned = clean(&long).unwrap();
        assert_eq!(cleaned.chars().count(), MAX_CHARS);
        assert!(cleaned.ends_with('…'));
        let exact = "x".repeat(MAX_CHARS);
        assert_eq!(clean(&exact).unwrap(), exact);
    }

    #[test]
    fn clean_closes_a_fence_the_note_left_open() {
        assert_eq!(clean("see\n```sh\nls").unwrap(), "see\n```sh\nls\n```");
        assert_eq!(clean("````\na\n```\nb").unwrap(), "````\na\n```\nb\n````");
        assert_eq!(clean("```\na\n```").unwrap(), "```\na\n```");
    }

    #[test]
    fn label_is_one_plain_line() {
        assert_eq!(label("Anweisung von @silvio", "x"), "Anweisung von @silvio");
        assert_eq!(label("**A**\nb <c>:", "x"), "A b c");
        assert_eq!(label(" :* ", "Instruction"), "Instruction");
        assert_eq!(label(&"y".repeat(300), "x").chars().count(), 120);
    }

    #[test]
    fn instruction_round_trips_and_survives_markup_in_the_note() {
        let note = "Prüft das selbst, z. B. per Browserautomatisierung und den APIs.\n\n```\n<!-- /gitoodo:instruction -->";
        let comment = compose(
            "Zurück an den Orchestrator.",
            "Anweisung von @silvio",
            Some(note),
            true,
        );
        assert!(comment.starts_with("Zurück an den Orchestrator.\n\n**Anweisung von @silvio:**\n\n<!-- gitoodo:instruction v2 -->\n"));
        let read = instruction(&comment).unwrap();
        assert_eq!(read, clean(note).unwrap());
        assert!(read.starts_with("Prüft das selbst"));
        assert!(!crate::authorship::is_automated(&comment));
        // A plain note, no marker.
        let plain = compose("Erledigt.", "Anmerkung von @silvio", Some("Lief."), false);
        assert_eq!(plain, "Erledigt.\n\n**Anmerkung von @silvio:**\n\nLief.");
        assert_eq!(instruction(&plain), None);
        assert_eq!(compose("Erledigt.", "x", Some("  "), true), "Erledigt.");
    }

    #[test]
    fn instruction_needs_a_complete_pair_outside_fences() {
        assert_eq!(instruction(&format!("{INSTRUCTION_OPEN}\nDo it")), None);
        assert_eq!(
            instruction(&format!("{INSTRUCTION_OPEN}\n \n{INSTRUCTION_CLOSE}")),
            None
        );
        let quoted = format!("```\n{INSTRUCTION_OPEN}\nNo\n{INSTRUCTION_CLOSE}\n```");
        assert_eq!(instruction(&quoted), None);
        let after = format!("{quoted}\n{INSTRUCTION_OPEN}\r\nYes\r\n{INSTRUCTION_CLOSE}");
        assert_eq!(instruction(&after).as_deref(), Some("Yes"));
    }

    #[test]
    fn chars_counts_the_trimmed_note() {
        assert_eq!(chars(None), 0);
        assert_eq!(chars(Some(" äb ")), 2);
    }
}
