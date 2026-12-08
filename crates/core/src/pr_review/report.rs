//! What the review writes on the forge: the line comment of a finding, the summary on the
//! conversation and the status check's line, in the language on the forge. Every text carries
//! Gitoodo's machine marker ([`crate::authorship::mark`]), so the review feedback round never takes
//! the review's own comments for a person's feedback.

use super::findings::Finding;
use super::store::Usage;
use super::texts::{Texts, texts};
use super::{FINDING_MARKER, Level, SUMMARY_MARKER, Severity};
use crate::forge_language::Locale;

/// Longest status line; GitHub takes 140 characters.
const STATUS_CHARS: usize = 140;

/// Why a review did not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// The agent is at its usage limit.
    Limit,
    /// The agent is not signed in (or cannot run the model, or its CLI is too old).
    Login,
    /// The agent is not installed on the computer the review runs on.
    Missing,
    /// The pull request's head or its base could not be fetched or checked out.
    Checkout,
    /// The agent ended with an error, timed out or answered nothing usable.
    Agent,
}

impl Failure {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Limit => "limit",
            Self::Login => "login",
            Self::Missing => "missing",
            Self::Checkout => "checkout",
            Self::Agent => "agent",
        }
    }

    const fn reason(self, t: &Texts) -> &'static str {
        match self {
            Self::Limit => t.reason_limit,
            Self::Login => t.reason_login,
            Self::Missing => t.reason_missing,
            Self::Checkout => t.reason_checkout,
            Self::Agent => t.reason_agent,
        }
    }
}

const fn level_name(level: Level, t: &Texts) -> &'static str {
    match level {
        Level::Quick => t.quick,
        Level::Standard => t.standard,
        Level::Thorough => t.thorough,
    }
}

const fn label(severity: Severity, t: &Texts) -> &'static str {
    match severity {
        Severity::Important => t.important,
        Severity::Note => t.note,
    }
}

/// The marker line that names finding `id` in its comment.
#[must_use]
pub fn finding_marker(id: &str) -> String {
    format!("<!-- {FINDING_MARKER} {id} -->")
}

/// The finding id a comment's `body` names, if it is one of the review's.
#[must_use]
pub fn finding_of(body: &str) -> Option<String> {
    let start = body.find(&format!("<!-- {FINDING_MARKER} "))? + FINDING_MARKER.len() + 6;
    let rest = &body[start..];
    let id: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    (!id.is_empty()).then_some(id)
}

fn place(finding: &Finding) -> String {
    match (finding.line, finding.end_line) {
        (Some(l), Some(e)) => format!("`{}:{l}-{e}`", finding.path),
        (Some(l), None) => format!("`{}:{l}`", finding.path),
        _ => format!("`{}`", finding.path),
    }
}

/// The line comment of `finding`.
#[must_use]
pub fn line_comment(finding: &Finding, locale: Locale) -> String {
    let t = texts(locale);
    let mut body = format!(
        "{}\n**{}** · {}",
        finding_marker(&finding.id),
        label(finding.severity, t),
        finding.title
    );
    if !finding.detail.is_empty() {
        body.push_str(&format!("\n\n{}", finding.detail));
    }
    crate::authorship::mark(&body)
}

/// The body of the review that carries the line comments (GitHub, Forgejo, Gitea).
#[must_use]
pub fn review_body(count: usize, locale: Locale) -> String {
    let t = texts(locale);
    crate::authorship::mark(&t.review_body.replace("{count}", &count.to_string()))
}

/// The answer on a finding the new state `sha` no longer has.
#[must_use]
pub fn resolved_reply(sha: &str, locale: Locale) -> String {
    crate::authorship::mark(&texts(locale).resolved_reply.replace("{sha}", short(sha)))
}

/// The answer on a finding the worker was given that state `sha` still has.
#[must_use]
pub fn still_there(sha: &str, locale: Locale) -> String {
    crate::authorship::mark(&texts(locale).still_there.replace("{sha}", short(sha)))
}

fn short(sha: &str) -> &str {
    sha.get(..10).unwrap_or(sha)
}

/// What the summary shows.
#[derive(Debug, Clone, Copy)]
pub struct Summary<'a> {
    pub level: Level,
    pub findings: &'a [Finding],
    /// Findings of the last review the new state no longer has.
    pub resolved: &'a [Finding],
    /// The diff was cut for the prompt.
    pub cut: bool,
    pub base: &'a str,
    pub head: &'a str,
    pub locale: Locale,
    /// What this review used (#2386); `None` leaves the line out.
    pub usage: Option<&'a Usage>,
}

/// `n` with the digit groups of `locale`.
fn count(n: u64, locale: Locale) -> String {
    let sep = match locale {
        Locale::De | Locale::Es => '.',
        _ => ',',
    };
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

/// A cost in US dollars as `locale` writes it; below a cent with four places.
fn dollars(cost: f64, locale: Locale) -> String {
    let places = if cost > 0.0 && cost < 0.01 { 4 } else { 2 };
    let number = format!("{cost:.places$}");
    match locale {
        Locale::De | Locale::Es => format!("{} US$", number.replace('.', ",")),
        _ => format!("US${number}"),
    }
}

fn duration(secs: u64, t: &Texts) -> String {
    let (m, s) = (secs / 60, secs % 60);
    if m == 0 {
        t.seconds.replace("{s}", &s.to_string())
    } else {
        t.minutes
            .replace("{m}", &m.to_string())
            .replace("{s}", &s.to_string())
    }
}

/// The line that says what one review used: duration, calls and tokens, and the cost only when
/// every call's agent reported one ("cost unknown" otherwise, never an estimate).
#[must_use]
pub fn usage_line(usage: &Usage, locale: Locale) -> String {
    let t = texts(locale);
    let spent = &usage.spent;
    let cost = spent.cost().map_or_else(
        || t.cost_unknown.to_owned(),
        |c| t.cost.replace("{cost}", &dollars(c, locale)),
    );
    let mut line = t
        .spent
        .replace("{duration}", &duration(usage.secs, t))
        .replace("{calls}", &count(spent.calls, locale))
        .replace("{tokens}", &count(spent.tokens(), locale))
        .replace("{input}", &count(spent.input, locale))
        .replace("{output}", &count(spent.output, locale))
        .replace("{cost}", &cost);
    if usage.forced {
        line.push(' ');
        line.push_str(t.forced);
    }
    line
}

/// The answer on a second `/gitoodo review` for state `sha`: it starts nothing.
#[must_use]
pub fn rerun_used(sha: &str, locale: Locale) -> String {
    crate::authorship::mark(
        &texts(locale)
            .rerun_used
            .replace("{sha}", short(sha))
            .replace("{command}", super::rerun::COMMAND),
    )
}

/// The answer on `/gitoodo review` in a repository whose review is off.
#[must_use]
pub fn rerun_off(sha: &str, locale: Locale) -> String {
    crate::authorship::mark(
        &texts(locale)
            .rerun_off
            .replace("{sha}", short(sha))
            .replace("{command}", super::rerun::COMMAND),
    )
}

/// The summary comment on the conversation. Without a finding it is a short note, never an
/// empty list. Findings that sit on no line of the diff are listed here with their place (the
/// fallback where a line comment cannot go).
#[must_use]
pub fn summary(s: &Summary<'_>) -> String {
    let t = texts(s.locale);
    let level = level_name(s.level, t);
    let mut out = format!(
        "{SUMMARY_MARKER}\n### {} · `{}`\n\n",
        t.heading,
        short(s.head)
    );
    if s.findings.is_empty() {
        out.push_str(&t.clean.replace("{level}", level));
    } else {
        out.push_str(
            &t.found
                .replace("{level}", level)
                .replace("{count}", &s.findings.len().to_string()),
        );
        out.push(' ');
        out.push_str(if super::findings::important(s.findings) > 0 {
            t.goes_back
        } else {
            t.only_reported
        });
        out.push('\n');
        for finding in s.findings {
            out.push_str(&format!(
                "\n- **{}** · {} · {}",
                label(finding.severity, t),
                place(finding),
                finding.title
            ));
            if !finding.inline {
                out.push_str(&format!(" _({})_", t.off_diff));
                if !finding.detail.is_empty() {
                    let detail = finding.detail.replace('\n', " ");
                    out.push_str(&format!("\n  {detail}"));
                }
            }
        }
    }
    if !s.resolved.is_empty() {
        out.push_str(&format!("\n\n**{}**\n", t.resolved_heading));
        for finding in s.resolved {
            out.push_str(&format!("\n- ~~{} · {}~~", place(finding), finding.title));
        }
    }
    if s.cut {
        out.push_str(&format!("\n\n{}", t.cut));
    }
    if let Some(usage) = s.usage {
        out.push_str(&format!("\n\n{}", usage_line(usage, s.locale)));
    }
    out.push_str(&format!(
        "\n\n<sub>{} {}</sub>",
        t.footer.replace("{base}", s.base),
        t.rerun_hint.replace("{command}", super::rerun::COMMAND)
    ));
    crate::authorship::mark(&out)
}

/// The state of the status check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusState {
    Pending,
    Success,
    Failure,
    /// The review could not run.
    Error,
}

/// The status check of a finished or running review: its state and its line.
#[must_use]
pub fn status(outcome: StatusOf<'_>, locale: Locale) -> (StatusState, String) {
    let t = texts(locale);
    let (state, line) = match outcome {
        StatusOf::Running(level) => (
            StatusState::Pending,
            t.status_running.replace("{level}", level_name(level, t)),
        ),
        StatusOf::Done(findings) => {
            let important = super::findings::important(findings);
            let notes = findings.len() - important;
            if important > 0 {
                (
                    StatusState::Failure,
                    t.status_important
                        .replace("{important}", &important.to_string())
                        .replace("{notes}", &notes.to_string()),
                )
            } else if notes > 0 {
                (
                    StatusState::Success,
                    t.status_notes.replace("{notes}", &notes.to_string()),
                )
            } else {
                (StatusState::Success, t.status_clean.to_owned())
            }
        }
        StatusOf::Failed(failure) => (
            StatusState::Error,
            t.status_failed.replace("{reason}", failure.reason(t)),
        ),
    };
    let line: String = line.chars().take(STATUS_CHARS).collect();
    (state, line)
}

/// What a status check reports.
#[derive(Debug, Clone, Copy)]
pub enum StatusOf<'a> {
    Running(Level),
    Done(&'a [Finding]),
    Failed(Failure),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr_review::Lens;

    fn finding(id: &str, severity: Severity, inline: bool) -> Finding {
        Finding {
            id: id.into(),
            path: "src/a.rs".into(),
            line: Some(12),
            end_line: None,
            severity,
            title: format!("title {id}"),
            detail: "why it is wrong".into(),
            lenses: [Lens::Logic].into(),
            inline,
        }
    }

    #[test]
    fn a_line_comment_names_its_finding_and_is_gitoodos_own() {
        let body = line_comment(
            &finding("ab12cd34ef", Severity::Important, true),
            Locale::De,
        );
        assert!(body.contains("**Wichtig** · title ab12cd34ef"));
        assert_eq!(finding_of(&body).as_deref(), Some("ab12cd34ef"));
        assert!(crate::authorship::is_automated(&body));
        assert_eq!(finding_of("plain text"), None);
        assert_eq!(
            finding_of("<!-- gitoodo:finding 0a1b-2 -->\nx").as_deref(),
            Some("0a1b-2")
        );
    }

    /// Contract (#2134): without a finding the summary is a short note, never an empty list;
    /// a finding off the diff stands in the summary with its place.
    #[test]
    fn the_summary_is_a_note_without_findings_and_lists_the_rest() {
        let base = Summary {
            level: Level::Standard,
            findings: &[],
            resolved: &[],
            cut: false,
            base: "dev",
            head: "0123456789abcdef",
            locale: Locale::De,
            usage: None,
        };
        let clean = summary(&base);
        assert!(clean.contains("Keine Befunde. Die Prüfung (Standard)"));
        assert!(!clean.contains("\n- "));
        assert!(clean.contains("`0123456789`") && clean.contains("`dev`"));
        let findings = [
            finding("a", Severity::Important, true),
            finding("b", Severity::Note, false),
        ];
        let resolved = [finding("c", Severity::Important, true)];
        let full = summary(&Summary {
            findings: &findings,
            resolved: &resolved,
            ..base
        });
        assert!(full.contains("2 Befund(e)") && full.contains("gehen an den Worker zurück"));
        assert!(full.contains(
            "- **Hinweis** · `src/a.rs:12` · title b _(nicht an einer Zeile des Diffs)_"
        ));
        assert!(full.contains("~~`src/a.rs:12` · title c~~"));
        for locale in Locale::ALL {
            assert!(summary(&Summary { locale, ..base }).contains(SUMMARY_MARKER));
        }
    }

    fn used(cost: Option<f64>) -> Usage {
        let mut spent = crate::pr_review::store::Spent::default();
        for _ in 0..2 {
            spent.add(&crate::triage::agent::Usage {
                input: 61_000,
                cached: 0,
                output: 2_100,
                cost_usd: cost,
            });
        }
        Usage {
            at: 0,
            secs: 252,
            head: "h".into(),
            level: Level::Standard,
            forced: false,
            failed: false,
            spent,
        }
    }

    /// Contract (#2386): the summary names this review's duration and tokens, and its cost only
    /// when the agent reported it; without one it says "cost unknown", never an estimate.
    #[test]
    fn the_summary_names_what_this_review_used() {
        let known = used(Some(0.21));
        let base = Summary {
            level: Level::Standard,
            findings: &[],
            resolved: &[],
            cut: false,
            base: "dev",
            head: "0123456789abcdef",
            locale: Locale::De,
            usage: Some(&known),
        };
        let text = summary(&base);
        assert!(text.contains(
            "Diese Prüfung: 4 min 12 s · 2 Aufrufe · 126.200 Tokens (122.000 Eingabe, 4.200 Ausgabe) · Kosten 0,42 US$"
        ));
        assert!(
            text.contains("`/gitoodo review`"),
            "the footer names the command"
        );
        let unknown = used(None);
        let text = summary(&Summary {
            usage: Some(&unknown),
            locale: Locale::En,
            ..base
        });
        assert!(text.contains("4 min 12 s · 2 calls · 126,200 tokens"));
        assert!(text.contains("· cost unknown"));
        assert!(!text.contains("US$"));
        let mut forced = used(Some(0.004));
        forced.forced = true;
        forced.secs = 40;
        let line = usage_line(&forced, Locale::En);
        assert!(line.contains("40 s ·") && line.contains("cost US$0.0080"));
        assert!(line.ends_with("Started again on request."));
        for locale in Locale::ALL {
            assert!(!usage_line(&unknown, locale).contains('{'), "{locale:?}");
            assert!(!rerun_used("abc", locale).contains('{'), "{locale:?}");
            assert!(!rerun_off("abc", locale).contains('{'), "{locale:?}");
        }
    }

    #[test]
    fn the_status_is_red_only_for_important_findings() {
        let notes = [finding("a", Severity::Note, true)];
        let both = [
            finding("a", Severity::Note, true),
            finding("b", Severity::Important, true),
        ];
        assert_eq!(
            status(StatusOf::Done(&[]), Locale::En),
            (StatusState::Success, "No findings".to_owned())
        );
        assert_eq!(
            status(StatusOf::Done(&notes), Locale::En).0,
            StatusState::Success
        );
        let (state, line) = status(StatusOf::Done(&both), Locale::De);
        assert_eq!(state, StatusState::Failure);
        assert_eq!(line, "1 wichtige(r) Befund(e), 1 Hinweis(e)");
        assert_eq!(
            status(StatusOf::Running(Level::Quick), Locale::En).0,
            StatusState::Pending
        );
        let (state, line) = status(StatusOf::Failed(Failure::Limit), Locale::En);
        assert_eq!(state, StatusState::Error);
        assert!(line.contains("usage limit"));
        for locale in Locale::ALL {
            assert!(
                status(StatusOf::Failed(Failure::Agent), locale)
                    .1
                    .chars()
                    .count()
                    <= 140
            );
        }
    }
}
