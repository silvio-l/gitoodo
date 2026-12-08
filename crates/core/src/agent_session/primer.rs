//! The context primer of an agent session (#433): a short template filled from current data.
//! The facts carry no credentials by construction, and the result is redacted and capped anyway,
//! because the user may edit the template.

use serde::Serialize;

/// Upper bound of the rendered primer in characters (about 400 tokens at four characters each).
pub const MAX_PRIMER_CHARS: usize = 1600;

/// The built-in template; `{placeholders}` are replaced by [`PrimerFacts`].
pub const DEFAULT_TEMPLATE: &str = "\
You are in a coding session the user opened from Gitoodo, a desktop app that turns forge issues \
into work for coding agents and routes their questions to humans.
Repository: {repo} on {forge}. Default branch: {default_branch}. Merge style: {merge_style}.
Working folder: {workspace}.
Gitoodo dispatcher right now: {dispatcher}.
Questions for humans go into a forge issue in the Gitoodo question format \
(https://gitoodo.com/spec/questions/v2/); never guess a human decision.
Reply to the user in {language}.
Do not start any work on your own. Wait for the user's first message.";

/// Data the primer is filled from. Deliberately without any token or URL credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrimerFacts {
    /// `owner/name`.
    pub repo: String,
    /// The forge kind and host, e.g. `Forgejo/Gitea at git.example.org`.
    pub forge: String,
    pub default_branch: String,
    pub merge_style: String,
    /// The folder the agent runs in and what it is (working copy or worktree on a branch).
    pub workspace: String,
    /// What the dispatcher does in this repo right now.
    pub dispatcher: String,
    /// The language the agent replies in, by its English name: the app language (#2313).
    pub language: String,
}

/// Fills `template` with `facts`, removes anything that looks like a credential and caps the
/// result at [`MAX_PRIMER_CHARS`].
#[must_use]
pub fn render(template: &str, facts: &PrimerFacts) -> String {
    let filled = template
        .replace("{repo}", &facts.repo)
        .replace("{forge}", &facts.forge)
        .replace("{default_branch}", &facts.default_branch)
        .replace("{merge_style}", &facts.merge_style)
        .replace("{workspace}", &facts.workspace)
        .replace("{dispatcher}", &facts.dispatcher)
        .replace("{language}", &facts.language);
    let clean: String = redact(&filled)
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let clean = clean.trim();
    if clean.chars().count() <= MAX_PRIMER_CHARS {
        return clean.to_owned();
    }
    clean.chars().take(MAX_PRIMER_CHARS).collect()
}

/// Adds the issue the session was opened for (#518) to a rendered primer, still within
/// [`MAX_PRIMER_CHARS`]: the primer gives way, never the focus line.
#[must_use]
pub fn with_focus(primer: &str, issue: Option<u64>) -> String {
    let Some(number) = issue else {
        return primer.to_owned();
    };
    let line = format!(
        "This session was opened for issue #{number}. Read it first, then wait for the user's instruction."
    );
    let room = MAX_PRIMER_CHARS.saturating_sub(line.chars().count() + 2);
    let head: String = primer.chars().take(room).collect();
    let head = head.trim_end();
    if head.is_empty() {
        line
    } else {
        format!("{head}\n\n{line}")
    }
}

/// Prefixes of well-known token formats (GitHub, GitLab, Anthropic, OpenAI, Google, Slack).
const TOKEN_PREFIXES: [&str; 9] = [
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "glpat-",
    "sk-ant-",
    "sk-",
    "AIza",
    "xox",
];

/// Whether one whitespace-separated word looks like a credential: a known token prefix, URL user
/// info, or a long unbroken run of hex/base64 characters (a Forgejo token is 40 hex digits).
fn secret_like(word: &str) -> bool {
    let bare = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
    if TOKEN_PREFIXES
        .iter()
        .any(|p| bare.starts_with(p) && bare.len() > p.len() + 8)
    {
        return true;
    }
    if let Some((_, rest)) = word.split_once("://")
        && rest
            .split('/')
            .next()
            .is_some_and(|host| host.contains('@'))
    {
        return true;
    }
    bare.len() >= 32
        && bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && bare.chars().any(|c| c.is_ascii_digit())
        && bare.chars().any(|c| c.is_ascii_alphabetic())
}

/// `text` with every credential-like word replaced by `[redacted]`; line breaks are kept.
#[must_use]
pub fn redact(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            line.split(' ')
                .map(|word| {
                    if secret_like(word) {
                        "[redacted]"
                    } else {
                        word
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> PrimerFacts {
        PrimerFacts {
            repo: "owner/app".into(),
            forge: "Forgejo/Gitea at git.example.org".into(),
            default_branch: "dev".into(),
            merge_style: "fast-forward".into(),
            workspace: "/home/u/src/app (the repository's own working copy)".into(),
            dispatcher: "one worker is working on issue #7".into(),
            language: "Spanish".into(),
        }
    }

    /// Rough token estimate: words plus punctuation runs, never below chars / 4.
    fn tokens(text: &str) -> usize {
        (text.chars().count() / 4).max(text.split_whitespace().count())
    }

    #[test]
    fn the_default_primer_names_every_fact_and_stays_well_below_500_tokens() {
        let primer = render(DEFAULT_TEMPLATE, &facts());
        for part in [
            "Gitoodo",
            "owner/app",
            "git.example.org",
            "Default branch: dev",
            "Merge style: fast-forward",
            "/home/u/src/app",
            "issue #7",
            crate::question::QUESTION_FORMAT_URL,
            "Do not start any work on your own",
            "Reply to the user in Spanish.",
        ] {
            assert!(primer.contains(part), "missing {part:?} in {primer}");
        }
        assert!(!primer.contains('{'), "unfilled placeholder in {primer}");
        assert!(tokens(&primer) < 300, "{} tokens", tokens(&primer));
    }

    /// The reply language comes from the app setting, never a fixed one (#2313).
    #[test]
    fn the_reply_language_follows_the_app_language() {
        let mut chinese = facts();
        chinese.language = "Simplified Chinese".into();
        let primer = render(DEFAULT_TEMPLATE, &chinese);
        assert!(primer.contains("Reply to the user in Simplified Chinese."));
        for fixed in ["German", "Deutsch", "Spanish"] {
            assert!(!primer.contains(fixed), "{fixed} in {primer}");
        }
        assert!(DEFAULT_TEMPLATE.contains("{language}"));
    }

    #[test]
    fn the_focus_line_names_the_issue_and_keeps_the_cap() {
        let primer = render(DEFAULT_TEMPLATE, &facts());
        assert_eq!(with_focus(&primer, None), primer);
        let focused = with_focus(&primer, Some(518));
        assert!(focused.starts_with(&primer));
        assert!(focused.ends_with("wait for the user's instruction."));
        assert!(focused.contains("issue #518"));
        let full = render(&"word ".repeat(2000), &facts());
        let capped = with_focus(&full, Some(518));
        assert!(capped.chars().count() <= MAX_PRIMER_CHARS);
        assert!(capped.contains("issue #518"));
    }

    #[test]
    fn an_edited_template_is_capped() {
        let long = "word ".repeat(2000);
        let primer = render(&long, &facts());
        assert!(primer.chars().count() <= MAX_PRIMER_CHARS);
        assert!(tokens(&primer) < 500);
    }

    #[test]
    fn credentials_never_reach_the_primer() {
        let template = concat!(
            "{repo} token ghp_abcdefghijklmnopqrstuvwxyz0123 and \
            https://user:secret@git.example.org/o/r and 0123456789abcdef0123456789abcdef01234567 \
            sk",
            "-ant-api03-abcdefghijkl glpat-abcdefghijklmnop"
        );
        let primer = render(template, &facts());
        for secret in [
            "ghp_",
            "user:secret",
            "0123456789abcdef0123456789abcdef01234567",
            "sk-ant-",
            "glpat-",
        ] {
            assert!(!primer.contains(secret), "{secret} leaked: {primer}");
        }
        assert!(primer.starts_with("owner/app token [redacted]"));
    }

    #[test]
    fn ordinary_text_and_paths_are_kept() {
        let text = "Working folder: /Users/me/Projekte/gitoodo/.claude/worktrees/agent-1 on dev";
        assert_eq!(redact(text), text);
    }
}
