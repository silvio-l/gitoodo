//! What a worker's own words and its last screen say about why a turn or a start went nowhere:
//! a question in the agent's last message (the turn-end hook's `last_assistant_message`,
//! [`crate::agent::hook_payload`]) that it asked in its text instead of with `gitoodo ask`, and
//! the cause of a start that exited before the agent's session came up ([`start_failure`]).

use crate::agent::AgentKind;

/// Phrases with which a message asks its reader to choose or to confirm, lower case, in the six
/// languages of the app (English, German, Spanish, Arabic, Hindi, Chinese). Only the end of the
/// message is searched ([`ASK_TAIL_CHARS`]): an earlier "should I" was answered by the work after
/// it.
const ASKING_PHRASES: &[&str] = &[
    // English
    "should i ",
    "shall i ",
    "do you want",
    "would you like",
    "would you prefer",
    "which option",
    "which one do you",
    "please confirm",
    "can you confirm",
    "let me know which",
    "let me know if you want",
    "please choose",
    "please pick",
    "your call",
    "waiting for your",
    // spellchecker:off (German and Spanish text)
    // German
    "soll ich",
    "möchtest du",
    "möchten sie",
    "willst du",
    "welche option",
    "welche variante",
    "bitte bestätige",
    "bitte bestätigen",
    "bitte wähle",
    "bitte wählen",
    "entscheide dich",
    "entscheiden sie",
    "gib mir bescheid",
    "sag mir bescheid",
    "warte auf deine",
    // spellchecker:on
    // Spanish
    "¿",
    "quieres que",
    "prefieres",
    "debo ",
    "por favor confirma",
    "confírmame",
    "elige ",
    "elija ",
    "qué opción",
    "cuál opción",
    "avísame",
    // Arabic
    "هل تريد",
    "هل تفضل",
    "أي خيار",
    "اختر",
    "يرجى التأكيد",
    "أكد لي",
    "أخبرني",
    // Hindi
    "क्या आप",
    "क्या मैं",
    "कौन सा विकल्प",
    "चुनें",
    "पुष्टि करें",
    "बताएं",
    // Chinese
    "是否需要",
    "是否继续",
    "请确认",
    "请选择",
    "选哪个",
    "你希望",
    "您希望",
    "要不要",
];

/// The end of a message searched for [`ASKING_PHRASES`].
const ASK_TAIL_CHARS: usize = 400;
/// At most this many characters of the question a reminder quotes.
pub const MAX_QUOTE_CHARS: usize = 200;

/// Whether `line` is one option of a numbered or lettered list: "1. …", "2) …", "(3) …", "a) …",
/// "B. …", also behind a list mark or a selection arrow.
fn option_line(line: &str) -> bool {
    let line = line
        .trim()
        .trim_start_matches(['-', '*', '•', '›', '❯', '>'])
        .trim_start();
    let line = line.strip_prefix('(').unwrap_or(line);
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let mark = if digits > 0 && digits <= 2 {
        &line[digits..]
    } else {
        let mut chars = line.chars();
        match chars.next() {
            Some(c) if c.is_ascii_alphabetic() => chars.as_str(),
            _ => return false,
        }
    };
    let mut rest = mark.chars();
    matches!(rest.next(), Some('.' | ')' | ':')) && rest.next().is_some_and(char::is_whitespace)
}

/// Whether the message ends with a list of at least two options (a list followed by a question
/// ends with its question mark).
fn ends_with_options(lines: &[&str]) -> bool {
    lines.iter().rev().take_while(|l| option_line(l)).count() >= 2
}

/// `text` on one line, at most `max` characters (its start).
fn shortened(text: &str, max: usize) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let cut: String = one.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// The question the agent's last message `message` asks the user, shortened for a quote
/// ([`MAX_QUOTE_CHARS`]): the message ends with a question mark, ends with numbered options, or
/// its end asks to choose or to confirm ([`ASKING_PHRASES`]). `None` for a message that asks
/// nothing. The quote is the message's last paragraph (with the one before a list of options).
#[must_use]
pub fn message_question(message: &str) -> Option<String> {
    let text = message.trim();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return None;
    }
    let end = text.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '*' | '_' | '`' | '"' | '\'' | ')' | '”' | '»')
    });
    let question_mark = end.ends_with(['?', '？', '؟']);
    let options = ends_with_options(&lines);
    let count = text.chars().count();
    let tail: String = text
        .chars()
        .skip(count.saturating_sub(ASK_TAIL_CHARS))
        .collect::<String>()
        .to_lowercase();
    let phrase = ASKING_PHRASES.iter().any(|p| tail.contains(p));
    if !(question_mark || options || phrase) {
        return None;
    }
    let paragraphs: Vec<&str> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let last = paragraphs.last().copied().unwrap_or(text);
    let only_options = last
        .lines()
        .filter(|l| !l.trim().is_empty())
        .all(option_line);
    let quote = match paragraphs.len() {
        n if only_options && n > 1 => format!("{} {last}", paragraphs[n - 2]),
        _ => last.to_owned(),
    };
    Some(shortened(&quote, MAX_QUOTE_CHARS))
}

/// Why an agent exited right after its start before its session came up (no session-start hook
/// arrived), read off its last screen lines ([`start_failure`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartFailure {
    /// It is not signed in, or its sign-in or key was refused.
    Login,
    /// It stopped at a start confirmation (folder trust, a start dialog).
    Trust,
    /// The session it was to take up is in use by another process.
    SessionInUse,
    /// The session it was to resume is not there.
    SessionMissing,
    /// It refused its model.
    Model,
}

impl StartFailure {
    /// A short, readable reason, for the machine's fault.
    #[must_use]
    pub const fn says(self) -> &'static str {
        match self {
            Self::Login => "it is not signed in",
            Self::Trust => "it stopped at a start confirmation",
            Self::SessionInUse => "its session is in use by another process",
            Self::SessionMissing => "the session to resume was not found",
            Self::Model => "it refused its model",
        }
    }
}

/// What a start's last screen says when the agent did not sign in (squashed, lower case).
const START_LOGIN: [&str; 6] = [
    "notloggedin",
    "pleaserun/login",
    "authenticationrequired",
    "invalidauthtoken",
    "oauthtokenhasexpired",
    "signinagaintocontinue",
];
/// The session to take up runs elsewhere.
const START_SESSION_IN_USE: [&str; 2] = ["isalreadyinuse", "sessionisinuse"];
/// The session to resume is gone.
const START_SESSION_MISSING: [&str; 3] = [
    "noconversationfoundwithsessionid",
    "noconversationfoundtocontinue",
    "failedtoresumesession",
];
/// At most this many characters at the end of the screen are read.
const START_TAIL_CHARS: usize = 4096;

/// Why the `agent` that exited before its session came up failed, read off the end of its
/// plain screen text `screen`: the sign-in, a start confirmation, a session in use or missing,
/// a refused model. `None` when the end of the screen says none of these.
#[must_use]
pub fn start_failure(agent: AgentKind, screen: &str) -> Option<StartFailure> {
    let count = screen.chars().count();
    let tail: String = screen
        .chars()
        .skip(count.saturating_sub(START_TAIL_CHARS))
        .collect();
    match crate::stall::blocking_prompt(&tail) {
        Some(crate::stall::StallCause::LoginPrompt) => return Some(StartFailure::Login),
        Some(crate::stall::StallCause::TrustPrompt) => return Some(StartFailure::Trust),
        _ => {}
    }
    let squashed: String = tail
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let has = |words: &[&str]| words.iter().any(|w| squashed.contains(w));
    if has(&START_LOGIN) {
        Some(StartFailure::Login)
    } else if has(&START_SESSION_IN_USE) && squashed.contains("session") {
        Some(StartFailure::SessionInUse)
    } else if has(&START_SESSION_MISSING) {
        Some(StartFailure::SessionMissing)
    } else if crate::agent::machine_model::screen_refusal(agent, &tail) {
        Some(StartFailure::Model)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_found_in_the_six_languages() {
        // spellchecker:off (German and Spanish text)
        let asking = [
            "I found two ways to fix the cache.\n\nShould I keep the old format or migrate it",
            "The build needs more memory.\n\nSoll ich ihn mit -j 2 starten oder warten?",
            "Hay dos caminos posibles. ¿Quieres que borre la rama antigua?",
            "يوجد خياران لإصلاح المشكلة. هل تريد أن أحذف الفرع القديم؟",
            "दो तरीके हैं। क्या आप चाहते हैं कि मैं पुरानी शाखा हटा दूँ?",
            "有两种修复方式。请确认是否删除旧分支？",
            "There are two ways to go:\n\n1. Keep the old schema\n2. Migrate now",
            "Zwei Wege sind möglich:\n\n1) Alte Tabelle behalten\n2) Jetzt migrieren\nWelche?",
            "Everything is ready. Please confirm that the release may be tagged.",
        ];
        for message in asking {
            assert!(message_question(message).is_some(), "{message}");
        }
        let plain = [
            "All tests pass. The pull request is open.",
            "Alle Tests grün; der Pull Request ist offen.",
            // spellchecker:on
            "Done, see http://host/x?page=2 for the report.",
            "Changes:\n1. Fixed the parser\n2. Added tests\n\nThe pull request is ready for review.",
            "",
        ];
        for message in plain {
            assert_eq!(message_question(message), None, "{message}");
        }
    }

    #[test]
    fn the_quote_is_the_last_paragraph_shortened() {
        let message = "I looked at the logs.\n\nWhich way do you want?\n\n1. Keep\n2. Drop";
        assert_eq!(
            message_question(message).as_deref(),
            Some("Which way do you want? 1. Keep 2. Drop")
        );
        let long = format!("Should I {}?", "really ".repeat(80));
        let quote = message_question(&long).unwrap();
        assert_eq!(quote.chars().count(), MAX_QUOTE_CHARS);
        assert!(quote.ends_with('…'));
        // An early question answered by the work after it does not count.
        let earlier = format!(
            "Should I go on? {}. All done.",
            "Yes, I went on and fixed it".repeat(20)
        );
        assert_eq!(message_question(&earlier), None);
    }

    #[test]
    fn a_failed_start_is_read_off_its_last_lines() {
        let agent = AgentKind::ClaudeCode;
        let cases = [
            (
                "Not logged in · Please run /login\n",
                Some(StartFailure::Login),
            ),
            (
                "Invalid API key · Fix external API key\n",
                Some(StartFailure::Login),
            ),
            (
                "Is this a project you created or one you trust?\n❯ 1. Yes, proceed\n",
                Some(StartFailure::Trust),
            ),
            (
                "Error: Session ID 0b8f2a3e-1111-4222-8333-944455556666 is already in use.\n",
                Some(StartFailure::SessionInUse),
            ),
            (
                "No conversation found with session ID: 0b8f2a3e-1111-4222-8333-944455556666\n",
                Some(StartFailure::SessionMissing),
            ),
            ("Segmentation fault\n", None),
            ("", None),
        ];
        for (screen, want) in cases {
            assert_eq!(start_failure(agent, screen), want, "{screen}");
        }
    }
}
