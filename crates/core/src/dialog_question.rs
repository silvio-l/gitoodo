//! The question Gitoodo posts when an issue worker's agent waited at a dialog in its session
//! (a permission, a question of its own) that nobody answered for the dispatcher's dialog hold
//! (`DIALOG_HOLD_MS`, 10 minutes). Instead of declining the dialog with Esc, the person gets the
//! dialog as a Gitoodo question on the issue (`docs/question-format.md`) and the worker is parked
//! until they answer; the answer reaches the worker when it resumes its session.
//!
//! The dialog is read off the bottom of the worker's screen: its text and, where it shows two to
//! four numbered choices, those as the question's options. Everything taken from the screen is
//! scrubbed of credentials and shortened. Gitoodo cannot know the right choice, so the question
//! recommends none.

use crate::agent::AgentKind;
use crate::dialog_question_texts::texts;
use crate::forge_language::Locale;
use crate::question::BlockKind;
use crate::question_render::{ADDRESSEE_UNSET, AskOption, AskQuestion, AskSpec, render_in};

/// Rows at the bottom of the screen read for the dialog.
const DIALOG_ROWS: usize = 15;
/// Most lines of the dialog's text above its choices.
const TEXT_LINES: usize = 4;
/// Most characters of the dialog's text in the question.
const TEXT_CHARS: usize = 300;
/// Most characters of one choice.
const OPTION_CHARS: usize = 80;

/// The dialog as read off the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    /// Its text (the lines above its choices, or its last lines), one line, scrubbed.
    pub text: String,
    /// Its numbered choices, two to four, in their order; empty when it shows none or more.
    pub options: Vec<String>,
}

/// What the question says about the wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogFacts {
    /// The issue's number, for the block id.
    pub number: u64,
    /// The worker's agent.
    pub agent: AgentKind,
    /// Minutes the dialog waited.
    pub minutes: u64,
    /// When it is asked (unix seconds), for the block id: a later dialog gets a new question.
    pub at: i64,
    pub dialog: Dialog,
}

/// A frame's or a hint's line, no part of the dialog's words.
fn chrome(line: &str) -> bool {
    let lower = line.to_lowercase();
    line.chars()
        .all(|c| matches!(c, '─' | '━' | '═' | '╭' | '╮' | '╰' | '╯' | '│' | '┃' | ' '))
        || lower.contains("esc to cancel")
        || lower.contains("enter to select")
        || lower.contains("to navigate")
}

/// The line without a frame's edges and a selection mark.
fn bare(line: &str) -> &str {
    line.trim()
        .trim_matches(['│', '┃', '|'])
        .trim()
        .trim_start_matches(['❯', '>', '›', '→'])
        .trim()
}

/// The choice a numbered line (`1. Yes`, `2) No`) names, with its number.
fn choice(line: &str) -> Option<(u32, &str)> {
    let line = bare(line);
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > 2 {
        return None;
    }
    let number = line[..digits].parse().ok()?;
    let rest = line[digits..].strip_prefix(['.', ')'])?;
    let label = rest.strip_prefix(' ')?.trim();
    (!label.is_empty()).then_some((number, label))
}

fn shortened(text: &str, max: usize) -> String {
    let one: String = crate::stall_solve::clean(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let cut: String = one.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The dialog at the bottom of `rows` (the worker's screen); `None` when nothing is left of it.
#[must_use]
pub fn read(rows: &str) -> Option<Dialog> {
    let lines: Vec<&str> = rows
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !chrome(l))
        .collect();
    let bottom = &lines[lines.len().saturating_sub(DIALOG_ROWS)..];
    // The last run of choices numbered 1, 2, 3, ….
    let mut options: Vec<&str> = Vec::new();
    let mut first = None;
    for (index, line) in bottom.iter().enumerate() {
        match choice(line) {
            Some((1, label)) => {
                options = vec![label];
                first = Some(index);
            }
            Some((n, label)) if usize::try_from(n).ok() == Some(options.len() + 1) => {
                options.push(label);
            }
            _ => {}
        }
    }
    let (text_lines, options): (&[&str], Vec<String>) = match first {
        Some(first) if options.len() >= 2 => (
            &bottom[first.saturating_sub(TEXT_LINES)..first],
            if options.len() <= 4 {
                options.iter().map(|o| shortened(o, OPTION_CHARS)).collect()
            } else {
                Vec::new()
            },
        ),
        _ => (
            &bottom[bottom.len().saturating_sub(TEXT_LINES)..],
            Vec::new(),
        ),
    };
    let text = shortened(
        &text_lines
            .iter()
            .map(|l| bare(l))
            .collect::<Vec<_>>()
            .join(" "),
        TEXT_CHARS,
    );
    (!text.is_empty() || !options.is_empty()).then_some(Dialog { text, options })
}

/// The question's block id.
#[must_use]
pub fn question_id(number: u64, at: i64) -> String {
    format!("dialog-{number}-{at}")
}

/// The question about `facts`' dialog in question format v2, its text in `locale`: the wait,
/// what the dialog shows, and its choices as options (no recommendation), or a free-text
/// question when it shows no two to four choices. Addressed to nobody yet: posting it
/// (`gitoodo ask`'s path) addresses it by the repository's rules.
///
/// # Errors
/// The spec breaks the format (never for a dialog [`read`] returned).
pub fn question(facts: &DialogFacts, locale: Locale) -> Result<String, String> {
    let texts = texts(locale);
    let mut context = vec![
        texts
            .intro
            .replace("{agent}", crate::resolver::agent_name(facts.agent))
            .replace("{minutes}", &facts.minutes.to_string()),
    ];
    if !facts.dialog.text.is_empty() {
        context.push(texts.shown.replace("{text}", &facts.dialog.text));
    }
    context.push(texts.after.to_owned());
    let question = if facts.dialog.options.len() >= 2 {
        AskQuestion {
            text: texts.choose.to_owned(),
            kind: "single".to_owned(),
            options: facts
                .dialog
                .options
                .iter()
                .map(|label| AskOption {
                    label: label.clone(),
                    consequence: Some(texts.goes_on.replace("{label}", label)),
                })
                .collect(),
            recommendation: None,
        }
    } else {
        AskQuestion {
            text: texts.answer.to_owned(),
            kind: "text".to_owned(),
            options: Vec::new(),
            recommendation: None,
        }
    };
    let spec = AskSpec {
        id: question_id(facts.number, facts.at),
        to: ADDRESSEE_UNSET.to_owned(),
        name: None,
        context,
        deadline: None,
        questions: vec![question],
    };
    render_in(&spec, BlockKind::Worker, locale)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A permission dialog as Claude Code draws it at the bottom of its screen. The fake token
    /// is put together so the source holds no token a secret scan would flag.
    const PERMISSION: &str = concat!(
        "⏺ Bash(cargo build)\n",
        "╭──────────────────────────────────────────╮\n",
        "│ Bash command                             │\n",
        "│   curl -H 'Authorization: Bearer ",
        "ghp_",
        "0123456789abcdef0123456789abcdef0123",
        "' https://x.test │\n",
        "│ Do you want to proceed?                  │\n",
        "│ ❯ 1. Yes                                 │\n",
        "│   2. Yes, and don't ask again            │\n",
        "│   3. No, and tell Claude what to do      │\n",
        "╰──────────────────────────────────────────╯\n",
    );

    #[test]
    fn a_dialog_is_read_with_its_choices_and_without_secrets() {
        let dialog = read(PERMISSION).unwrap();
        assert_eq!(
            dialog.options,
            [
                "Yes",
                "Yes, and don't ask again",
                "No, and tell Claude what to do"
            ]
        );
        assert!(
            dialog.text.contains("Do you want to proceed?"),
            "{}",
            dialog.text
        );
        assert!(
            dialog.text.starts_with("⏺ Bash(cargo build) Bash command"),
            "{}",
            dialog.text
        );
        assert!(!dialog.text.contains("ghp_0123"), "{}", dialog.text);
        // A question with its hint line.
        let question = "Which branch?\n\n❯ 1. main\n  2. dev\n\nEnter to select · ↑/↓ to navigate · Esc to cancel\n";
        let dialog = read(question).unwrap();
        assert_eq!(dialog.options, ["main", "dev"]);
        assert_eq!(dialog.text, "Which branch?");
    }

    #[test]
    fn a_dialog_without_two_to_four_choices_has_none() {
        let dialog = read("Trust the files in this folder?\nPress y or n\n").unwrap();
        assert!(dialog.options.is_empty());
        assert_eq!(dialog.text, "Trust the files in this folder? Press y or n");
        let many = "Pick a model\n1. a\n2. b\n3. c\n4. d\n5. e\n";
        let dialog = read(many).unwrap();
        assert!(dialog.options.is_empty());
        assert_eq!(dialog.text, "Pick a model");
        // An older numbered list above a newer one: the newer counts.
        let two = "1. old\n2. older\nNow choose\n1. yes\n2. no\n";
        assert_eq!(read(two).unwrap().options, ["yes", "no"]);
        assert_eq!(read("\n   \n────\n"), None);
    }

    #[test]
    fn the_question_follows_the_format_in_every_language() {
        let facts = DialogFacts {
            number: 42,
            agent: AgentKind::ClaudeCode,
            minutes: 10,
            at: 1_795_000_000,
            dialog: read(PERMISSION).unwrap(),
        };
        for locale in Locale::ALL {
            let block = question(&facts, locale).unwrap();
            let [parsed] = crate::question::parse_questions(&block).try_into().unwrap();
            assert_eq!(parsed.id, "dialog-42-1795000000");
            assert_eq!(parsed.questions.len(), 1);
            assert_eq!(parsed.questions[0].options.as_ref().map(Vec::len), Some(3));
            assert!(parsed.questions[0].recommended.is_empty());
            assert!(!block.contains("ghp_0123"));
        }
        let free = DialogFacts {
            dialog: read("Trust the files in this folder?\n").unwrap(),
            ..facts
        };
        let block = question(&free, Locale::En).unwrap();
        let [parsed] = crate::question::parse_questions(&block).try_into().unwrap();
        assert!(parsed.questions[0].options.is_none());
        assert!(block.contains("Trust the files in this folder?"));
    }
}
