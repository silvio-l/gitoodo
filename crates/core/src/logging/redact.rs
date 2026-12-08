//! Central redaction and injection guard. Every value that reaches the log passes through
//! [`clean_field`]; nothing else writes to the file.
//!
//! Three independent layers keep secrets out:
//! 1. Field names: values of sensitive keys (`token`, `authorization`, `body`, ...) are replaced
//!    wholesale, whatever they contain.
//! 2. Known values: every [`crate::secrets::Token`] registers its value here on creation; any
//!    occurrence in any field or message is replaced.
//! 3. Patterns, replaced even if never registered: `Authorization:` / `Private-Token:` header
//!    values, `Bearer`/`Basic`/`token` credentials, `access_token=` style query values, the
//!    userinfo of URLs (`https://user:secret@host`, `https://x-access-token:...@host`) and
//!    well-known token prefixes (GitHub `ghp_`, GitLab `glpat-`, Anthropic `sk-ant-`, ...).
//!
//! The word `token` only counts when a credential-shaped value follows (at least
//! [`MIN_SCHEME_CREDENTIAL`] characters, or [`MIN_SECRET_LEN`] with a digit), so prose such as
//! "token check ok" or "token rejected" stays readable. A bare 40-hex Forgejo/Gitea token is not
//! matched on its own (it looks like a commit hash); it is caught as a registered value, in a
//! header, after a scheme word, in a query or in a URL.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use zeroize::Zeroizing;

/// Replacement text for anything removed by redaction.
pub const REDACTED: &str = "[redacted]";
/// Maximum characters per logged value; longer values are cut and marked.
pub const MAX_FIELD_CHARS: usize = 1024;
const TRUNCATED: &str = "...[truncated]";
/// Shorter values are not registered: they would scrub ordinary words from the log.
const MIN_SECRET_LEN: usize = 8;
/// Oldest registered values are forgotten first; a desktop app holds a few tokens, plus the
/// credentials its carried setup references (`carry`), all far below this.
const MAX_SECRETS: usize = 512;

static SECRETS: Mutex<VecDeque<Zeroizing<String>>> = Mutex::new(VecDeque::new());

/// Field names whose values are never logged. Matched case-insensitively as substrings, except
/// `auth` (matched exactly so that `author` stays readable) and [`TOKEN_COUNT_KEYS`] (exact LLM
/// token counter fields that carry usage counts rather than credentials).
const SENSITIVE_KEY_PARTS: &[&str] = &[
    "token",
    "authorization",
    "password",
    "passwd",
    "secret",
    "cookie",
    "body",
    "credential",
    "api_key",
    "apikey",
    "private_key",
];

/// LLM token counter field names that carry usage counts, never credentials. Matched
/// case-insensitively and exactly so credential plural keys (`access_tokens`, `refresh_tokens`,
/// `tokens`) stay sensitive.
const TOKEN_COUNT_KEYS: &[&str] = &[
    "input_tokens",
    "output_tokens",
    "cached_tokens",
    "cached_input_tokens",
    "cache_read_tokens",
    "cache_read_input_tokens",
    "cache_write_tokens",
    "cache_write_input_tokens",
    "cache_creation_tokens",
    "cache_creation_input_tokens",
    "total_tokens",
    "reasoning_tokens",
    "thinking_tokens",
    "prompt_tokens",
    "completion_tokens",
];

/// A value after `token `, `bearer ` or `basic ` this long is always a credential.
const MIN_SCHEME_CREDENTIAL: usize = 20;

/// Prefixes of forge and agent tokens that are recognised even when the value was never
/// registered.
const TOKEN_PREFIXES: &[&str] = &[
    "sk-ant-",
    "github_pat_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "glpat-",
    "gloas-",
    "glptt-",
    "gldt-",
    "glrt-",
];

/// Remembers a secret value so it is scrubbed from every later log line.
pub fn register_secret(value: &str) {
    let value = value.trim();
    if value.chars().count() < MIN_SECRET_LEN {
        return;
    }
    let mut secrets = SECRETS.lock().unwrap_or_else(PoisonError::into_inner);
    if secrets.iter().any(|known| known.as_str() == value) {
        return;
    }
    if secrets.len() >= MAX_SECRETS {
        secrets.pop_front();
    }
    secrets.push_back(Zeroizing::new(value.to_owned()));
}

/// `true` when `key` is an LLM token counter field whose numeric value is usage telemetry, not a
/// credential.
#[must_use]
pub fn is_token_count_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    TOKEN_COUNT_KEYS.contains(&key.as_str())
}

/// `true` when values under this field name must never be logged.
#[must_use]
pub fn is_sensitive_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    if TOKEN_COUNT_KEYS.contains(&key.as_str()) {
        return false;
    }
    key == "auth" || SENSITIVE_KEY_PARTS.iter().any(|part| key.contains(part))
}

/// Redacts secrets, neutralises control characters and caps the length of one value.
#[must_use]
pub fn clean_field(value: &str) -> String {
    truncate(&escape_controls(&scrub(value)))
}

/// Removes registered secrets and credential patterns from free text.
#[must_use]
pub fn scrub(value: &str) -> String {
    let mut out = value.to_owned();
    {
        let secrets = SECRETS.lock().unwrap_or_else(PoisonError::into_inner);
        for secret in secrets.iter() {
            if out.contains(secret.as_str()) {
                out = out.replace(secret.as_str(), REDACTED);
            }
        }
    }
    for header in ["authorization:", "private-token:"] {
        out = redact_after(&out, header, is_header_value_char, Shape::Any);
    }
    // `Bearer`/`Basic` are rarely prose: any value of secret length goes. "token" is an
    // everyday word in this app, so only a credential-shaped value after it counts.
    for scheme in ["bearer ", "basic "] {
        out = redact_after(&out, scheme, is_credential_char, Shape::SecretLength);
    }
    out = redact_after(&out, "token ", is_credential_char, Shape::Credential);
    for key in [
        "access_token=",
        "private_token=",
        "token=",
        "x-access-token:",
    ] {
        out = redact_after(&out, key, is_credential_char, Shape::Any);
    }
    out = redact_userinfo(&out);
    for prefix in TOKEN_PREFIXES {
        out = redact_prefixed(&out, prefix, 1);
    }
    // OpenAI style `sk-...`: only long runs, so `sk-learn` or a `sk-1` id stay.
    out = redact_prefixed(&out, "sk-", MIN_SCHEME_CREDENTIAL);
    out
}

/// What a run after a marker must look like to be replaced.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// Any non-empty value (headers, query values).
    Any,
    /// At least [`MIN_SECRET_LEN`] characters.
    SecretLength,
    /// Long enough, or of secret length with a digit in it: "token rejected" is prose,
    /// "token 0123456789abcdef..." is not.
    Credential,
}

fn matches_shape(run: &str, shape: Shape) -> bool {
    match shape {
        Shape::Any => !run.is_empty(),
        Shape::SecretLength => run.chars().count() >= MIN_SECRET_LEN,
        Shape::Credential => {
            let len = run.chars().count();
            len >= MIN_SCHEME_CREDENTIAL
                || (len >= MIN_SECRET_LEN && run.chars().any(|c| c.is_ascii_digit()))
        }
    }
}

/// Replaces the userinfo of every `scheme://userinfo@host` with [`REDACTED`].
fn redact_userinfo(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut pos = 0;
    while let Some(found) = value[pos..].find("://") {
        let start = pos + found + 3;
        out.push_str(&value[pos..start]);
        let end = value[start..]
            .find(|c: char| {
                matches!(c, '/' | '@' | '?' | '#' | '"' | '\'' | '<' | '>') || c.is_whitespace()
            })
            .map_or(value.len(), |i| start + i);
        if end > start && value[end..].starts_with('@') {
            out.push_str(REDACTED);
        } else {
            out.push_str(&value[start..end]);
        }
        pos = end;
    }
    out.push_str(&value[pos..]);
    out
}

fn is_credential_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '~' | '+' | '/' | '=')
}

fn is_header_value_char(c: char) -> bool {
    !matches!(c, '\n' | '\r' | '"' | '\'' | ',' | ';' | '}')
}

/// Replaces the run of `keep` chars after each case-insensitive `marker` (skipping spaces) when
/// it has the `shape` of a secret.
fn redact_after(value: &str, marker: &str, keep: fn(char) -> bool, shape: Shape) -> String {
    let lower = value.to_ascii_lowercase();
    let mut out = String::with_capacity(value.len());
    let mut pos = 0;
    while let Some(found) = lower[pos..].find(marker) {
        let start = pos + found + marker.len();
        let skipped = value[start..].len() - value[start..].trim_start_matches(' ').len();
        let run_start = start + skipped;
        let run_len: usize = value[run_start..]
            .chars()
            .take_while(|c| keep(*c))
            .map(char::len_utf8)
            .sum();
        out.push_str(&value[pos..run_start]);
        let run = value[run_start..run_start + run_len].trim_end();
        if matches_shape(run, shape) {
            out.push_str(REDACTED);
            out.push_str(&value[run_start + run.len()..run_start + run_len]);
        } else {
            out.push_str(&value[run_start..run_start + run_len]);
        }
        pos = run_start + run_len;
    }
    out.push_str(&value[pos..]);
    out
}

/// Replaces `prefix` plus its token characters (at least `min` of them) wherever the prefix
/// starts a word.
fn redact_prefixed(value: &str, prefix: &str, min: usize) -> String {
    let mut out = String::with_capacity(value.len());
    let mut pos = 0;
    while let Some(found) = value[pos..].find(prefix) {
        let start = pos + found;
        let at_word_start = value[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
        let end = start
            + prefix.len()
            + value[start + prefix.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                .map(char::len_utf8)
                .sum::<usize>();
        out.push_str(&value[pos..start]);
        if at_word_start && end >= start + prefix.len() + min {
            out.push_str(REDACTED);
        } else {
            out.push_str(&value[start..end]);
        }
        pos = end;
    }
    out.push_str(&value[pos..]);
    out
}

/// Characters that could fake a new line or reorder text in a viewer.
fn needs_escape(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
        )
        || ('\u{202a}'..='\u{202e}').contains(&c)
        || ('\u{2066}'..='\u{2069}').contains(&c)
}

/// Writes control, line-separator and bidi characters as visible `\u{..}` text, so a value can
/// never start a new log line or disguise itself as another field, even in a plain-text viewer.
fn escape_controls(value: &str) -> String {
    if !value.chars().any(needs_escape) {
        return value.to_owned();
    }
    let mut out = String::with_capacity(value.len() + 8);
    for c in value.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if needs_escape(c) => out.push_str(&format!("\\u{{{:04x}}}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

fn truncate(value: &str) -> String {
    match value.char_indices().nth(MAX_FIELD_CHARS) {
        None => value.to_owned(),
        Some((cut, _)) => format!("{}{TRUNCATED}", &value[..cut]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_keys() {
        for key in [
            "token",
            "tokens",
            "access_token",
            "access_tokens",
            "refresh_token",
            "refresh_tokens",
            "auth_token",
            "private_token",
            "api_token",
            "csrf_token",
            "secret_input_tokens",
            "Authorization",
            "body",
            "response_body",
            "auth",
            "Cookie",
        ] {
            assert!(is_sensitive_key(key), "{key}");
        }
        for key in ["author", "host", "status", "event", "account_id"] {
            assert!(!is_sensitive_key(key), "{key}");
        }
    }

    #[test]
    fn token_counter_keys_are_not_sensitive() {
        for key in [
            "input_tokens",
            "output_tokens",
            "cached_tokens",
            "cached_input_tokens",
            "cache_read_tokens",
            "cache_read_input_tokens",
            "cache_write_tokens",
            "cache_write_input_tokens",
            "cache_creation_tokens",
            "cache_creation_input_tokens",
            "total_tokens",
            "reasoning_tokens",
            "thinking_tokens",
            "prompt_tokens",
            "completion_tokens",
            "INPUT_TOKENS",
        ] {
            assert!(!is_sensitive_key(key), "{key}");
            assert!(is_token_count_key(key), "{key}");
        }
        assert!(!is_token_count_key("access_token"));
        assert!(!is_token_count_key("author"));
    }

    #[test]
    fn registered_secret_is_scrubbed_anywhere() {
        register_secret("s3cr3t-value-for-scrub-test");
        let out = scrub("failed for s3cr3t-value-for-scrub-test at host");
        assert_eq!(out, "failed for [redacted] at host");
    }

    #[test]
    fn register_secret_boundary_and_multiple_distinct_values() {
        // One character short of MIN_SECRET_LEN is ignored; exact MIN_SECRET_LEN is registered.
        register_secret("1234567");
        assert_eq!(scrub("keep 1234567"), "keep 1234567");

        register_secret("min8char");
        register_secret("second-distinct-secret-99");
        assert_eq!(
            scrub("first=min8char second=second-distinct-secret-99"),
            "first=[redacted] second=[redacted]"
        );
    }

    #[test]
    fn short_values_are_not_registered() {
        register_secret("abc");
        assert_eq!(scrub("abc def"), "abc def");
    }

    #[test]
    fn header_and_scheme_patterns() {
        assert_eq!(
            scrub("Authorization: Bearer abcdefgh12345678"),
            "Authorization: [redacted]"
        );
        assert_eq!(
            scrub("Authorization: Bearer abcdefgh12345678\nnext: ok"),
            "Authorization: [redacted]\nnext: ok"
        );
        assert_eq!(
            scrub("Authorization: Bearer abcdefgh12345678, next=ok"),
            "Authorization: [redacted], next=ok"
        );
        assert_eq!(
            scrub("sent bearer abcdefgh12345678 ok"),
            "sent bearer [redacted] ok"
        );
        assert_eq!(scrub("token 0123456789abcdef0123"), "token [redacted]");
        assert_eq!(scrub("token check failed"), "token check failed");
        // Empty userinfo before `@` must not be rewritten to `[redacted]@`.
        assert_eq!(
            scrub("https://@example.com/path"),
            "https://@example.com/path"
        );
    }

    /// The over-eager rule of #749: the word after "token" was eaten whenever it had 8 letters.
    #[test]
    fn prose_after_scheme_words_stays_readable() {
        for prose in [
            "token rejected",
            "token check ok",
            "token check failed",
            "token expired",
            "token accepted by codeberg.org",
            "the token is missing; tokens configured: 3",
        ] {
            assert_eq!(scrub(prose), prose);
        }
        assert_eq!(scrub("token abc12345"), "token [redacted]");
    }

    #[test]
    fn realistic_forge_and_agent_tokens() {
        let forgejo = "0123456789abcdef0123456789abcdef01234567";
        // Split, so secret scanners do not flag the fake tokens.
        let github = concat!("ghp", "_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
        let fine_grained = concat!(
            "github",
            "_pat_11ABCDEFG0abcdefghijkl_mnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
        );
        let gitlab = concat!("glpat", "-xYz12_AbCdEfGhIjKlMn");
        let cases = [
            format!("Authorization: token {forgejo}"),
            format!("GET /api/v1/user?access_token={forgejo} -> 401"),
            format!("fatal: unable to access 'https://user:{forgejo}@git.example.org/o/r.git/'"),
            format!(
                "remote: Invalid credentials for https://x-access-token:{github}@github.com/o/r"
            ),
            format!("push failed: {fine_grained} was rejected"),
            format!("clone https://oauth2:{gitlab}@gitlab.com/g/p.git failed"),
            format!("PRIVATE-TOKEN: {gitlab}"),
            format!("401 {{\"message\":\"bad credentials\",\"token\":\"{github}\"}}"),
            concat!(
                "agent error: invalid x-api-key sk",
                "-ant-api03-AbCdEf0123456789_xyzXYZ-abcdefghij"
            )
            .to_owned(),
            concat!("codex: sk", "-proj-AbCdEfGh0123456789IjKlMnOpQrSt rejected").to_owned(),
            format!("token={forgejo}&state=open"),
            format!("bearer {github}"),
        ];
        for case in &cases {
            let out = scrub(case);
            for secret in [
                forgejo,
                github,
                fine_grained,
                gitlab,
                "sk-ant-api03",
                "sk-proj-AbCd",
            ] {
                assert!(!out.contains(secret), "{case} -> {out}");
            }
            assert!(out.contains(REDACTED), "{case} -> {out}");
        }
        // The host of a URL survives, only the userinfo goes.
        assert_eq!(
            scrub("https://user:pass@codeberg.org/o/r"),
            "https://[redacted]@codeberg.org/o/r"
        );
        assert_eq!(
            scrub("see https://codeberg.org/o/r/issues/3 and a@b.c"),
            "see https://codeberg.org/o/r/issues/3 and a@b.c"
        );
        assert_eq!(scrub("uses sk-learn and sk-1"), "uses sk-learn and sk-1");
    }

    #[test]
    fn prefixed_tokens() {
        assert_eq!(scrub("x ghp_ABCdef123 y"), "x [redacted] y");
        assert_eq!(scrub("(glpat-xYz_12-3)"), "([redacted])");
        assert_eq!(scrub("noghp_abc"), "noghp_abc");
    }

    #[test]
    fn control_characters_cannot_start_a_line() {
        let out = clean_field("ok\n{\"level\":\"error\"}\r\u{1b}[31m\u{2028}\u{202e}");
        assert!(!out.contains('\n') && !out.contains('\r') && !out.contains('\u{1b}'));
        assert_eq!(
            out,
            "ok\\n{\"level\":\"error\"}\\r\\u{001b}[31m\\u{2028}\\u{202e}"
        );
    }

    #[test]
    fn long_values_are_capped() {
        let out = clean_field(&"ä".repeat(MAX_FIELD_CHARS + 50));
        assert_eq!(out.chars().count(), MAX_FIELD_CHARS + TRUNCATED.len());
        assert!(out.ends_with(TRUNCATED));
        assert_eq!(clean_field("short"), "short");
    }
}
