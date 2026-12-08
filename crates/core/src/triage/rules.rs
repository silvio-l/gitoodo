//! The user's own triage rules (`docs/orchestrator/triage.md`, "Own rules"): free text for all
//! repositories (`settings.json` → `ai.triage.rules`) and per repository
//! (`orchestration.json` → `repos[].triage_rules`). Both go into every triage call as a marked
//! section of the system prompt that wins over the built-in rules where they conflict; the
//! repository's rules win over the general ones. Short on purpose: every character is paid on
//! every call.

/// Longest rules text per place (general, one repository), in characters: about 400 tokens.
pub const MAX_RULES_CHARS: usize = 1_500;

/// A rules text over [`MAX_RULES_CHARS`]: refused, kept as typed in the field to shorten.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the triage rules are {chars} characters long, at most {max} are allowed", max = MAX_RULES_CHARS)]
pub struct TooLong {
    pub chars: usize,
}

/// The text as stored and sent: line breaks as `\n`, no control characters (a tab is a space),
/// no trailing blanks, at most one empty line in a row, trimmed. A code fence is broken up so the
/// text cannot close the prompt's own quoting.
#[must_use]
pub fn clean(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(text.len());
    let mut empty = 0;
    for line in text.split('\n') {
        let line: String = line
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|c| !c.is_control())
            .collect();
        let line = line.trim_end();
        if line.trim().is_empty() {
            empty += 1;
            if empty > 1 || out.is_empty() {
                continue;
            }
        } else {
            empty = 0;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out.trim().replace("```", "'''").replace("\"\"\"", "'''")
}

/// The cleaned text, or [`TooLong`] when it is longer than [`MAX_RULES_CHARS`].
///
/// # Errors
/// The cleaned text is too long.
pub fn check(text: &str) -> Result<String, TooLong> {
    let cleaned = clean(text);
    let chars = cleaned.chars().count();
    if chars > MAX_RULES_CHARS {
        return Err(TooLong { chars });
    }
    Ok(cleaned)
}

/// The cleaned text cut to [`MAX_RULES_CHARS`]: for a file edited by hand, which nothing refuses.
#[must_use]
pub fn cut(text: &str) -> String {
    let cleaned = clean(text);
    if cleaned.chars().count() <= MAX_RULES_CHARS {
        return cleaned;
    }
    cleaned
        .chars()
        .take(MAX_RULES_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// The own rules of one triage call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnRules<'a> {
    /// For all repositories.
    pub general: &'a str,
    /// For the triaged repository; wins over `general` where they conflict.
    pub repo: &'a str,
}

impl OwnRules<'_> {
    /// Whether any own rule applies.
    #[must_use]
    pub fn any(&self) -> bool {
        !clean(self.general).is_empty() || !clean(self.repo).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_cleaned_for_the_prompt() {
        assert_eq!(clean("  \n\n"), "");
        assert_eq!(
            clean("\r\n Security findings are at least p1.  \r\n\r\n\r\n\tUI cosmetics p3\u{7}\n"),
            "Security findings are at least p1.\n\n UI cosmetics p3"
        );
        assert_eq!(clean("a ```\nb \"\"\" c"), "a '''\nb ''' c");
    }

    #[test]
    fn rules_over_the_limit_are_refused_or_cut() {
        let fits = "x".repeat(MAX_RULES_CHARS);
        assert_eq!(check(&fits).unwrap(), fits);
        let long = "ä".repeat(MAX_RULES_CHARS + 1);
        assert_eq!(
            check(&long),
            Err(TooLong {
                chars: MAX_RULES_CHARS + 1
            })
        );
        assert_eq!(cut(&long).chars().count(), MAX_RULES_CHARS);
        // Blanks around the text do not count.
        assert!(check(&format!("\n\n  {fits}  \n")).is_ok());
    }

    #[test]
    fn only_text_counts_as_a_rule() {
        assert!(!OwnRules::default().any());
        assert!(
            !OwnRules {
                general: " \n ",
                repo: ""
            }
            .any()
        );
        assert!(
            OwnRules {
                general: "",
                repo: "UI cosmetics p3"
            }
            .any()
        );
    }
}
