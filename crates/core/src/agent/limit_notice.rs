//! The usage-limit notice a coding agent prints in its own terminal, read off the worker's
//! screen. An interactive session that hits its subscription limit says so in one line and then
//! sits at its prompt: no hook fires for it (Codex has no limit hook, Gemini CLI none at all),
//! so without this the run looked busy for as long as nobody looked into it.
//!
//! [`find`] reads the bottom of the screen for the agent's own words, with the reset time when
//! the line names one (`try again at Nov 24th, 2026 2:39 PM`, `resets 3pm (Europe/Berlin)`,
//! `Access resets at 2:05 AM`), resolved in the time zone of the machine the agent runs on. The
//! line must begin with the notice (after the bullet or frame glyphs the agent draws before it),
//! so the same words inside a diff, a file or a quoted log never count.

use super::AgentKind;
use jiff::Timestamp;
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;

/// How many lines from the bottom of the screen are read: the notice stays right above the
/// prompt while the agent waits there.
const LINES: usize = 40;
/// How many following lines one notice may wrap over (the agents wrap long lines themselves).
const WRAP_LINES: usize = 4;
/// The wait after a Gemini CLI quota notice without a reset time: no usage source can say when
/// it ends, so no new Gemini worker starts on that login for this long (and the next notice
/// renews it).
pub const GEMINI_COOLDOWN_SECS: i64 = 3600;

/// One usage-limit notice on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// When the limit ends (unix seconds), if the notice names it.
    pub until: Option<i64>,
    /// The notice as one line (whitespace collapsed): tells one notice from the next, so the
    /// same line still on screen after the reset is not taken again.
    pub line: String,
}

/// The last usage-limit notice of `agent` at the bottom of `screen`, with its reset resolved in
/// `tz` (the time zone of the machine the agent runs on) relative to `now` (unix seconds).
#[must_use]
pub fn find(agent: AgentKind, screen: &str, now: i64, tz: &TimeZone) -> Option<Notice> {
    let lines: Vec<&str> = screen.lines().collect();
    let bottom = &lines[lines.len().saturating_sub(LINES)..];
    let start = bottom
        .iter()
        .rposition(|line| opens_notice(agent, &normalize(strip_glyphs(line))))?;
    let mut message = strip_glyphs(bottom[start]).to_owned();
    for next in bottom.iter().skip(start + 1).take(WRAP_LINES) {
        let text = strip_glyphs(next);
        // A blank line, the agent's prompt or a frame's edge ends the notice.
        if text.is_empty() || text.starts_with(['›', '>', '❯', '▌', '╭', '╰', '─']) {
            break;
        }
        message.push(' ');
        message.push_str(text);
    }
    let line = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let until = reset_in(agent, &normalize(&line), now, tz)
        .or_else(|| (agent == AgentKind::Gemini).then(|| now.saturating_add(GEMINI_COOLDOWN_SECS)));
    Some(Notice { until, line })
}

/// The glyphs an agent draws before a message: bullets, tree and frame lines, warning and error
/// marks, the bracket of Gemini CLI's `[API Error: ...]`. Quotes, `+`/`-` of a diff and line
/// numbers are none, so a notice quoted in a diff or a file never begins a line.
const GLYPHS: &[char] = &[
    '■', '⎿', '●', '⏺', '•', '✕', '✗', '✖', '⚠', '!', '│', '┃', '[', '*', '·', '\u{fe0f}',
];

/// The line without the glyphs and spaces an agent draws before a message, and without a frame
/// line at its end.
fn strip_glyphs(line: &str) -> &str {
    line.trim_start_matches(|c: char| c.is_whitespace() || GLYPHS.contains(&c))
        .trim_end_matches(|c: char| c.is_whitespace() || c == '│' || c == '┃')
}

/// Lower case with the typographic apostrophe as a plain one.
fn normalize(text: &str) -> String {
    text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'")
}

/// Whether a line (stripped and normalized) begins a usage-limit notice of `agent`.
fn opens_notice(agent: AgentKind, line: &str) -> bool {
    match agent {
        AgentKind::Codex => {
            line.starts_with("you've hit your usage limit")
                || line.starts_with("your workspace is out of credits")
                || line.starts_with("you hit your spend cap")
        }
        AgentKind::ClaudeCode => claude_opens(line),
        AgentKind::Gemini => gemini_opens(line),
        AgentKind::Antigravity => antigravity_opens(line),
        // No known limit notice (#1821): their workers end by themselves.
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => false,
    }
}

/// Claude Code's limit lines: `Claude AI usage limit reached|<epoch>`, `Claude usage limit
/// reached. Your limit will reset at 3pm`, `5-hour limit reached ∙ resets 3pm`, `Weekly limit
/// reached ∙ resets Oct 9, 3pm`, `You've hit your limit · resets 3pm (Europe/Berlin)`, `You've
/// hit your weekly limit · resets Nov 24 at 2pm`. A warning (`Approaching usage limit`) is none.
fn claude_opens(line: &str) -> bool {
    if line.starts_with("approaching") {
        return false;
    }
    if let Some(rest) = line.strip_prefix("you've hit your ") {
        // "you've hit your limit", "... session limit", "... weekly limit", "... opus limit"
        let head = rest.split(['·', '∙', '.', ',', '|']).next().unwrap_or("");
        return head.split_whitespace().count() <= 3 && head.contains("limit");
    }
    let head = line
        .split(['·', '∙', '.', ',', '|'])
        .next()
        .unwrap_or("")
        .trim();
    head.ends_with("limit reached") && head.split_whitespace().count() <= 5
}

/// Gemini CLI's quota lines: `You have exhausted your daily quota ...`, `You have reached your
/// daily ... quota limit`, `Usage limit reached for all Pro models`, `Quota exceeded for quota
/// metric ...`, and its API error line carrying `RESOURCE_EXHAUSTED` or the quota words.
fn gemini_opens(line: &str) -> bool {
    let quota = line.contains("quota")
        && (line.contains("exceeded") || line.contains("exhausted") || line.contains("reached"));
    line.starts_with("you have exhausted your")
        || line.starts_with("you have reached your")
        || line.starts_with("usage limit reached")
        || line.starts_with("quota exceeded")
        || (line.starts_with("api error") && (quota || line.contains("resource_exhausted")))
}

/// Antigravity's quota lines (the Google model backend's words, like Gemini CLI's): `You have
/// exhausted your quota ...`, `You have reached your ... limit`, `Usage limit reached ...`,
/// `Quota exceeded ...`, `Resource exhausted ...`, and an error line carrying
/// `RESOURCE_EXHAUSTED`. Its windows and resets come from `agy -p /usage`, so a notice without a
/// reset time only marks the run as waiting.
fn antigravity_opens(line: &str) -> bool {
    gemini_opens(line)
        || [
            "individual quota reached",
            "quota reached",
            "daily quota reached",
        ]
        .iter()
        .any(|opening| {
            line.strip_prefix(opening).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with('.') || rest.starts_with(" for this model.")
            })
        })
        || line.starts_with("resource exhausted")
        || line.starts_with("resource_exhausted")
        || (line.starts_with("error") && line.contains("resource_exhausted"))
}

/// The reset `agent` names in `text` (a notice or an error message: "try again at …", "resets
/// in …"), resolved in `tz` relative to `now` (unix seconds).
#[must_use]
pub fn reset_named(agent: AgentKind, text: &str, now: i64, tz: &TimeZone) -> Option<i64> {
    reset_in(agent, &normalize(text), now, tz)
}

/// The reset named in a notice (normalized), resolved to unix seconds.
fn reset_in(agent: AgentKind, text: &str, now: i64, tz: &TimeZone) -> Option<i64> {
    // `Claude AI usage limit reached|1748345600`: the reset as unix seconds.
    if let Some((_, rest)) = text.split_once('|') {
        let digits: String = rest
            .trim()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(at) = digits.parse::<i64>()
            && at > now
        {
            return Some(at);
        }
    }
    for marker in [
        "try again at ",
        "continuing automatically at ",
        "access resets at ",
        "will reset at ",
        "resets at ",
        "reset at ",
        "resets ",
    ] {
        if let Some(at) = text.find(marker)
            && let Some(when) = point_in_time(&text[at + marker.len()..], now, tz)
        {
            return Some(when);
        }
    }
    for marker in ["try again in ", "retry in ", "resets in "] {
        if let Some(at) = text.find(marker)
            && let Some(secs) = duration(&text[at + marker.len()..])
        {
            return Some(now.saturating_add(secs));
        }
    }
    // Gemini CLI's daily quota ends at midnight Pacific time, Google's day for its quotas.
    if agent == AgentKind::Gemini && text.contains("daily") {
        return next_pacific_midnight(now);
    }
    None
}

/// Words of a point in time: `[month day[,] [year][,] [at]] time [(zone)]`.
fn point_in_time(text: &str, now: i64, local: &TimeZone) -> Option<i64> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .take(8)
        .collect();
    let mut i = 0;
    let mut day: Option<(i8, i8, Option<i16>)> = None;
    if let Some(month) = words.first().and_then(|w| month_of(w)) {
        let d = words.get(1).and_then(|w| day_of(w))?;
        i = 2;
        let year = words
            .get(2)
            .and_then(|w| (w.len() == 4).then(|| w.parse::<i16>().ok()).flatten());
        if year.is_some() {
            i = 3;
        }
        day = Some((month, d, year));
        if words.get(i) == Some(&"at") {
            i += 1;
        }
    }
    // A date alone (`resets Oct 24`) is its start.
    let (clock, used) = match clock_of(&words[i.min(words.len())..]) {
        Some(found) => found,
        None if day.is_some() => (Time::midnight(), 0),
        None => return None,
    };
    i += used;
    let zone = words
        .get(i)
        .and_then(|w| w.strip_prefix('('))
        .map(|w| w.trim_end_matches(['(', ')', '.']))
        .and_then(|name| {
            // The zone names keep their case in the tz database; the text was lowered.
            text.find(&format!("({name}"))
                .and_then(|_| zone_named(name))
        });
    let tz = zone.as_ref().unwrap_or(local);
    let today = Timestamp::from_second(now)
        .ok()?
        .to_zoned(tz.clone())
        .date();
    let at = |date: Date| -> Option<i64> {
        Some(
            date.to_datetime(clock)
                .to_zoned(tz.clone())
                .ok()?
                .timestamp()
                .as_second(),
        )
    };
    match day {
        Some((month, d, year)) => {
            let year = year.unwrap_or(today.year());
            let when = at(Date::new(year, month, d).ok()?)?;
            // A date without its year that passed belongs to the next year.
            if when < now - 86_400 && words.get(2).is_none_or(|w| w.len() != 4) {
                at(Date::new(year + 1, month, d).ok()?)
            } else {
                Some(when)
            }
        }
        None => {
            let when = at(today)?;
            if when > now {
                Some(when)
            } else {
                at(today.tomorrow().ok()?)
            }
        }
    }
}

/// A month by its English name or abbreviation (`nov`, `november`, `sept`).
fn month_of(word: &str) -> Option<i8> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let word = word.trim_end_matches('.');
    if word.len() < 3 {
        return None;
    }
    MONTHS
        .iter()
        .position(|m| word.starts_with(m))
        .and_then(|i| i8::try_from(i + 1).ok())
}

/// A day of the month, with or without its ordinal (`24`, `24th`, `1st`).
fn day_of(word: &str) -> Option<i8> {
    let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '.');
    digits.parse::<i8>().ok().filter(|d| (1..=31).contains(d))
}

/// A clock time at the start of `words`: `2:39 pm`, `2:39pm`, `3pm`, `14:39`, `2 am`, with how
/// many words it took.
fn clock_of(words: &[&str]) -> Option<(Time, usize)> {
    let first = words.first()?.trim_end_matches('.');
    let (number, mut suffix, mut used) = match first.find(|c: char| c.is_ascii_alphabetic()) {
        Some(at) => (&first[..at], first[at..].to_owned(), 1),
        None => (first, String::new(), 1),
    };
    if suffix.is_empty()
        && let Some(next) = words.get(1)
    {
        let next = next.trim_end_matches('.');
        if matches!(next, "am" | "pm" | "a.m" | "p.m") {
            suffix = next.to_owned();
            used = 2;
        }
    }
    let (hour, minute) = match number.split_once(':') {
        Some((h, m)) => (h.parse::<i8>().ok()?, m.get(..2)?.parse::<i8>().ok()?),
        None => (number.parse::<i8>().ok()?, 0),
    };
    let hour = match suffix.replace('.', "").as_str() {
        "am" if (1..=12).contains(&hour) => hour % 12,
        "pm" if (1..=12).contains(&hour) => hour % 12 + 12,
        // A bare hour is no time ("in 3 days"); a 24-hour clock has its minutes.
        "" if number.contains(':') && (0..24).contains(&hour) => hour,
        _ => return None,
    };
    Some((Time::new(hour, minute, 0, 0).ok()?, used))
}

/// A duration in words: `2 hours 5 minutes`, `3 days`, `41.3s`, `1h 20m`.
fn duration(text: &str) -> Option<i64> {
    let mut total = 0i64;
    let mut number: Option<f64> = None;
    let mut found = false;
    // Give compact countdowns like "4h4m31s" the same boundaries as "4h 4m 31s".
    let mut spaced = String::with_capacity(text.len());
    let mut after_unit = false;
    for ch in text.chars() {
        if after_unit && ch.is_ascii_digit() {
            spaced.push(' ');
        }
        spaced.push(ch);
        after_unit = ch.is_ascii_alphabetic();
    }
    for token in spaced
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .take(8)
    {
        let split = token
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(token.len());
        let (digits, unit) = token.split_at(split);
        if !digits.is_empty() {
            number = digits.trim_end_matches('.').parse::<f64>().ok();
        }
        let unit = unit.trim_end_matches(['.', ')']);
        if unit.is_empty() {
            continue;
        }
        let Some(n) = number.take() else {
            if unit == "and" {
                continue;
            }
            break;
        };
        let secs = match unit {
            u if u.starts_with("ms") => 0.0,
            u if u.starts_with('d') => n * 86_400.0,
            u if u.starts_with('h') => n * 3600.0,
            u if u.starts_with("mi") || u == "m" => n * 60.0,
            u if u.starts_with('s') => n,
            _ => break,
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a few days in seconds, rounded up"
        )]
        let secs = secs.ceil() as i64;
        total = total.saturating_add(secs);
        found = true;
    }
    (found && total > 0).then_some(total)
}

/// A time zone the notice names in brackets (`(Europe/Berlin)`), looked up case-insensitively
/// in the time zone database.
fn zone_named(lower: &str) -> Option<TimeZone> {
    let name = jiff::tz::db()
        .available()
        .find(|n| n.as_str().eq_ignore_ascii_case(lower))?;
    TimeZone::get(name.as_str()).ok()
}

/// The next midnight in Los Angeles; without a time zone database the standard offset (eight
/// hours behind UTC), which is never earlier than the real one.
fn next_pacific_midnight(now: i64) -> Option<i64> {
    let tz = TimeZone::get("America/Los_Angeles")
        .unwrap_or_else(|_| TimeZone::fixed(jiff::tz::offset(-8)));
    let today = Timestamp::from_second(now)
        .ok()?
        .to_zoned(tz.clone())
        .date();
    Some(
        today
            .tomorrow()
            .ok()?
            .to_zoned(tz)
            .ok()?
            .timestamp()
            .as_second(),
    )
}

/// Words of a Pi turn's error that mean the account's usage limit or quota, not a passing
/// failure: the errors Pi itself never retries for it (its providers' usage-limit and quota
/// errors, a spent balance or budget) and the ChatGPT plan's limit. A rate limit alone is none:
/// Pi retries it by itself.
const PI_QUOTA_WORDS: &[&str] = &[
    "usage limit",
    "gousagelimiterror",
    "freeusagelimiterror",
    "insufficient_quota",
    "available balance",
    "out of budget",
    "quota exceeded",
    "exceeded your current quota",
    "resource_exhausted",
    "billing",
    "subscription_sharing_usage_limit_exceeded",
    "subscription_sharing_workplace_individual_usage_limit_exceeded",
    "\"code\":1308",
];

/// Whether the error of a failed Pi turn (its `errorMessage`) says the account is at its usage
/// limit or quota (`PI_QUOTA_WORDS`), and when that ends if the message names it
/// (`Try again in ~12 min.`, `resets at 3pm`), resolved in `tz` relative to `now` (unix
/// seconds). `None`: another failure.
#[must_use]
pub fn pi_quota(message: &str, now: i64, tz: &TimeZone) -> Option<Option<i64>> {
    let text = normalize(&message.split_whitespace().collect::<Vec<_>>().join(" "));
    if !PI_QUOTA_WORDS.iter().any(|w| text.contains(w)) {
        return None;
    }
    Some(
        stamped_reset(&text, now, tz)
            .or_else(|| reset_in(AgentKind::Pi, &text.replace('~', ""), now, tz)),
    )
}

/// A reset written as a date and clock (`will reset at 2026-11-20 14:00:00`), in `tz`.
fn stamped_reset(text: &str, now: i64, tz: &TimeZone) -> Option<i64> {
    let at = text.find("reset at ")? + "reset at ".len();
    let stamp: String = text[at..].chars().take(19).collect();
    let civil: jiff::civil::DateTime = stamp.replace(' ', "T").parse().ok()?;
    let when = civil.to_zoned(tz.clone()).ok()?.timestamp().as_second();
    (when > now).then_some(when)
}

/// Detects Pi's failed auto-compaction error near the bottom of a worker screen
/// ("Auto-compaction failed: Summarization failed: generation hit the token cap and the summary is
/// incomplete"), which otherwise traps the session in a repeating compaction loop.
#[must_use]
pub fn pi_compaction_failed(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    let start = lines.len().saturating_sub(LINES);
    lines[start..].iter().any(|raw| {
        let lower = raw.trim().to_ascii_lowercase();
        lower.contains("auto-compaction failed:")
            || lower.contains("generation hit the token cap and the summary is incomplete")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-20 09:00 UTC, a Friday.
    const NOW: i64 = 1_795_165_200;

    fn berlin() -> TimeZone {
        TimeZone::fixed(jiff::tz::offset(1))
    }

    fn at(text: &str) -> i64 {
        text.parse::<Timestamp>().unwrap().as_second()
    }

    fn found(agent: AgentKind, screen: &str) -> Option<Notice> {
        find(agent, screen, NOW, &berlin())
    }

    /// The errors of a failed Pi turn as its providers word them: the account's limit or quota
    /// (with its reset where it names one), not a passing failure.
    #[test]
    fn pi_quota_errors_are_a_usage_limit() {
        let quota = |m: &str| pi_quota(m, NOW, &berlin());
        assert_eq!(
            quota("You have hit your ChatGPT usage limit (plus plan). Try again in ~12 min."),
            Some(Some(NOW + 12 * 60))
        );
        assert_eq!(
            quota(
                r#"429 {"type":"error","error":{"type":"GoUsageLimitError","message":"Monthly usage limit reached"}}"#
            ),
            Some(None)
        );
        assert_eq!(
            quota(
                r#"429 You exceeded your current quota, please check your plan and billing details. {"error":{"code":"insufficient_quota"}}"#
            ),
            Some(None)
        );
        assert_eq!(
            quota(
                r#"429 {"error":{"code":1308,"message":"Usage limit reached for 5 hour. Your limit will reset at 2026-11-20 14:00:00"}}"#
            ),
            Some(Some(at("2026-11-20T13:00:00Z")))
        );
        assert_eq!(
            quota("402 Insufficient balance: your available balance is too low"),
            Some(None)
        );
        // A passing failure, a rate limit Pi retries itself, a refused key: none.
        assert_eq!(quota("overloaded"), None);
        assert_eq!(quota("429 rate limited, please slow down"), None);
        assert_eq!(quota("401 invalid x-api-key"), None);
        assert_eq!(quota("Request aborted"), None);
    }

    #[test]
    fn now_is_what_the_tests_say() {
        assert_eq!(NOW, at("2026-11-20T09:00:00Z"));
    }

    /// The bottom of the screen of the resolver run on a Windows worker machine that sat at its
    /// prompt for over 40 minutes while it read "working": the notice, the agent's own background
    /// terminal, the idle prompt.
    #[test]
    fn codex_week_notice_from_a_real_screen() {
        let screen = include_str!("limit_fixtures/codex-weekly.txt");
        let notice = found(AgentKind::Codex, screen).unwrap();
        assert_eq!(notice.until, Some(at("2026-11-24T13:39:00Z")));
        assert!(
            notice
                .line
                .starts_with("You\u{2019}ve hit your usage limit."),
            "{}",
            notice.line
        );
        assert!(notice.line.ends_with("2:39 PM."), "{}", notice.line);
    }

    /// The notice wrapped by a narrow terminal: the reset on the next line still counts.
    #[test]
    fn codex_notice_wrapped_over_two_lines() {
        let screen = "■ You\u{2019}ve hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try\n  again at Nov 24th, 2026 2:39 PM.\n\n› Ask Codex to do anything\n";
        let notice = found(AgentKind::Codex, screen).unwrap();
        assert_eq!(notice.until, Some(at("2026-11-24T13:39:00Z")));
    }

    #[test]
    fn codex_notice_variants() {
        let cases = [
            // Same day: the time alone.
            (
                "■ You've hit your usage limit. Upgrade to Pro (https://openai.com/chatgpt/pricing), visit https://chatgpt.com/codex/settings/usage to purchase more credits or try again at 3:05 PM.",
                Some(at("2026-11-20T14:05:00Z")),
            ),
            // A time earlier than now is tomorrow's.
            (
                "■ You've hit your usage limit. Try again at 8:15 AM.",
                Some(at("2026-11-21T07:15:00Z")),
            ),
            (
                "■ You've hit your usage limit. To get more access now, send a request to your admin or try again at Nov 21st, 2026 1:00 AM.",
                Some(at("2026-11-21T00:00:00Z")),
            ),
            ("■ You’ve hit your usage limit. Try again later.", None),
            (
                "■ You've hit your usage limit. Upgrade to Plus to continue using Codex (https://openai.com/chatgpt/pricing).",
                None,
            ),
        ];
        for (screen, until) in cases {
            let notice = found(AgentKind::Codex, screen).unwrap_or_else(|| panic!("{screen}"));
            assert_eq!(notice.until, until, "{screen}");
        }
    }

    #[test]
    fn claude_notice_variants() {
        let cases = [
            (
                "⎿  Claude AI usage limit reached|1795172400",
                Some(1_795_172_400),
            ),
            (
                "  ⎿  5-hour limit reached ∙ resets 3pm\n     /upgrade to increase your usage limit.",
                Some(at("2026-11-20T14:00:00Z")),
            ),
            (
                "  ⎿  You've hit your limit · resets 3pm (Europe/Berlin)",
                Some(at("2026-11-20T14:00:00Z")),
            ),
            (
                "  ⎿  You've hit your limit · resets 3pm (America/New_York)",
                Some(at("2026-11-20T20:00:00Z")),
            ),
            (
                "  ⎿  Weekly limit reached ∙ resets Nov 24, 3pm",
                Some(at("2026-11-24T14:00:00Z")),
            ),
            (
                "  ⎿  You've hit your weekly limit · resets Nov 24 at 2:30pm (Europe/Berlin)",
                Some(at("2026-11-24T13:30:00Z")),
            ),
            (
                "  ⎿  Opus weekly limit reached ∙ resets Nov 22, 7am",
                Some(at("2026-11-22T06:00:00Z")),
            ),
            (
                "Claude usage limit reached. Your limit will reset at 11pm (Europe/Berlin).",
                Some(at("2026-11-20T22:00:00Z")),
            ),
            (
                "  ⎿  Session limit reached ∙ resets 7pm",
                Some(at("2026-11-20T18:00:00Z")),
            ),
            (
                "  ⎿  Opus weekly limit reached ∙ resets Nov 24",
                Some(at("2026-11-23T23:00:00Z")),
            ),
            (
                "  ⎿ \u{a0}You've hit your 5-hour limit · resets 11:50am (Europe/Berlin)",
                Some(at("2026-11-20T10:50:00Z")),
            ),
        ];
        for (screen, until) in cases {
            let notice = found(AgentKind::ClaudeCode, screen).unwrap_or_else(|| panic!("{screen}"));
            assert_eq!(notice.until, until, "{screen}");
        }
    }

    /// A worker's transcript at its 5-hour limit: the notice, the agent's own wait, a "continue"
    /// typed too early, the notice again and the footer that says so.
    #[test]
    fn claude_session_at_its_limit_from_a_real_screen() {
        let screen = include_str!("limit_fixtures/claude-session.txt");
        let notice = found(AgentKind::ClaudeCode, screen).unwrap();
        assert_eq!(notice.until, Some(at("2026-11-20T10:50:00Z")));
    }

    #[test]
    fn gemini_notice_variants() {
        let cases = [
            (
                "✕ [API Error: You have exhausted your daily quota on this model.]",
                // Midnight in Los Angeles (UTC-8 in November).
                Some(at("2026-11-21T08:00:00Z")),
            ),
            (
                "✕ [API Error: {\"error\":{\"code\":429,\"message\":\"Resource has been exhausted (e.g. check quota).\",\"status\":\"RESOURCE_EXHAUSTED\"}}]",
                // No reset named: the conservative cooldown.
                Some(NOW + GEMINI_COOLDOWN_SECS),
            ),
            (
                "Usage limit reached for all Pro models.\nAccess resets at 2:05 AM GMT+1.",
                Some(at("2026-11-21T01:05:00Z")),
            ),
            (
                "✕ [API Error: Quota exceeded for quota metric 'Gemini 2.5 Pro Requests' and limit 'Gemini 2.5 Pro Requests per day per user per tier'. Please retry in 41.3s.]",
                Some(NOW + 42),
            ),
        ];
        for (screen, until) in cases {
            let notice = found(AgentKind::Gemini, screen).unwrap_or_else(|| panic!("{screen}"));
            assert_eq!(notice.until, until, "{screen}");
        }
    }

    /// Gemini CLI's quota dialog in its frame, built from its own message lines.
    #[test]
    fn gemini_quota_dialog() {
        let screen = include_str!("limit_fixtures/gemini-quota.txt");
        let notice = found(AgentKind::Gemini, screen).unwrap();
        assert_eq!(notice.until, Some(at("2026-11-20T14:05:00Z")));
        assert!(
            notice
                .line
                .starts_with("Usage limit reached for all Pro models.")
        );
    }

    #[test]
    fn antigravity_notice_variants() {
        let cases = [
            // Real Antigravity screen output when individual quota is exhausted.
            (
                "⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 4h4m31s.",
                Some(at("2026-11-20T13:04:31Z")),
            ),
            // Wrapped over two lines above the prompt.
            (
                "⚠ Individual quota reached. Please upgrade your subscription to increase your limits.\n  Resets in 4h4m31s.\n\n> ",
                Some(at("2026-11-20T13:04:31Z")),
            ),
            (
                "⚠ Quota reached. Resets in 4m31s.",
                Some(at("2026-11-20T09:04:31Z")),
            ),
            (
                "⚠ Daily quota reached. Resets in 1d2h3m4s.",
                Some(at("2026-11-21T11:03:04Z")),
            ),
            (
                "⚠ Individual quota reached for this model. Try again later.",
                None,
            ),
        ];
        for (screen, until) in cases {
            let notice =
                found(AgentKind::Antigravity, screen).unwrap_or_else(|| panic!("{screen}"));
            assert_eq!(notice.until, until, "{screen}");
        }
    }

    /// The same words elsewhere are no notice: in a diff or source the agent shows, as a
    /// warning, of another agent, or scrolled far above the bottom.
    #[test]
    fn the_same_words_elsewhere_are_no_notice() {
        let quiet = [
            (AgentKind::Antigravity, "Quota reached its peak yesterday."),
            (
                AgentKind::Codex,
                "  +  \"You've hit your usage limit. Visit https://chatgpt.com/settings/usage\",",
            ),
            (
                AgentKind::Codex,
                "• Searched for \"You've hit your usage limit\" in crates/core",
            ),
            (
                AgentKind::ClaudeCode,
                "  ⎿  Approaching usage limit · resets at 3pm",
            ),
            (
                AgentKind::ClaudeCode,
                "  ⎿  /upgrade to increase your usage limit.",
            ),
            (
                AgentKind::ClaudeCode,
                "● The usage limit reached message is parsed in limit_notice.rs",
            ),
            (
                AgentKind::Gemini,
                "✦ I'll look at how the quota exceeded error is shown.",
            ),
            (AgentKind::Codex, "  ⎿  5-hour limit reached ∙ resets 3pm"),
            (
                AgentKind::Antigravity,
                "● The individual quota reached message is parsed in limit_notice.rs",
            ),
            (
                AgentKind::Antigravity,
                "  +  \"⚠ Individual quota reached. Resets in 4h4m31s.\",",
            ),
            (
                AgentKind::Antigravity,
                "• Searched for \"Individual quota reached\" in crates/core",
            ),
            (
                AgentKind::Antigravity,
                "⚠ Approaching quota reached · resets in 1h",
            ),
            (
                AgentKind::ClaudeCode,
                "⚠ Individual quota reached. Resets in 4h4m31s.",
            ),
        ];
        for (agent, screen) in quiet {
            assert_eq!(found(agent, screen), None, "{screen}");
        }
        let far = format!(
            "■ You've hit your usage limit. Try again at 3:05 PM.\n{}",
            "line\n".repeat(LINES)
        );
        assert_eq!(found(AgentKind::Codex, &far), None);
    }

    #[test]
    fn durations_and_clocks() {
        assert_eq!(duration("2 hours 5 minutes."), Some(7500));
        assert_eq!(duration("3 days"), Some(259_200));
        assert_eq!(duration("1h 20m"), Some(4800));
        assert_eq!(duration("41.3s."), Some(42));
        assert_eq!(duration("4h4m31s."), Some(14_671));
        assert_eq!(duration("4m31s."), Some(271));
        assert_eq!(duration("1d2h3m4s"), Some(93_784));
        assert_eq!(duration("a moment"), None);
        assert_eq!(
            clock_of(&["2:39", "pm."]).map(|c| c.0),
            Time::new(14, 39, 0, 0).ok()
        );
        assert_eq!(clock_of(&["12am"]).map(|c| c.0), Time::new(0, 0, 0, 0).ok());
        assert_eq!(
            clock_of(&["14:39"]).map(|c| c.0),
            Time::new(14, 39, 0, 0).ok()
        );
        assert_eq!(clock_of(&["3"]), None);
    }

    #[test]
    fn pi_compaction_failure_detected_near_bottom_of_screen() {
        assert!(pi_compaction_failed(
            "Took 1m 30s\n\nAuto-compaction failed: Summarization failed: generation hit the token cap and the summary is incomplete\n"
        ));
        assert!(!pi_compaction_failed("test result: ok. 5 passed; 0 failed"));
        let scrolled_away = format!(
            "Auto-compaction failed: Summarization failed\n{}",
            "ok\n".repeat(LINES + 2)
        );
        assert!(!pi_compaction_failed(&scrolled_away));
    }
}
