//! Keeps secrets out of the memory: a text that looks like a token, key or password is refused.
//!
//! Tokens belong in the system store only (never in files), so the memory takes where a secret is
//! found ("the forge token is in the keychain, service X, account Y"), never the secret itself.
//! The checks are deliberately cautious: a false refusal costs a rewording, a stored secret would
//! leak into every agent's context.

use serde::Serialize;

/// Why a text was refused; never carries the matched value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    /// A forge or agent token by its well-known prefix (`ghp_…`, `glpat-…`, `sk-ant-…`).
    TokenPrefix,
    /// A private key block (`-----BEGIN … PRIVATE KEY-----`).
    PrivateKey,
    /// A cloud access key id (`AKIA…`).
    AccessKey,
    /// A signed web token (`eyJ….eyJ….…`).
    WebToken,
    /// A password in a URL (`https://user:secret@host`).
    UrlPassword,
    /// A value after a secret's name (`password=…`, `API_TOKEN: …`).
    Assignment,
    /// A long random-looking run of letters and digits (a bare 40-hex token, a base64 key).
    RandomString,
}

impl SecretKind {
    /// What was found, for the refusal message.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::TokenPrefix => "a token (known token prefix)",
            Self::PrivateKey => "a private key",
            Self::AccessKey => "an access key id",
            Self::WebToken => "a signed web token",
            Self::UrlPassword => "a password in a URL",
            Self::Assignment => "a value after a secret's name (password, token, key)",
            Self::RandomString => "a long random string (a bare token or key)",
        }
    }
}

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
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxs-",
    "AIza",
    "sk-",
];

/// Names whose value is a secret: matched case-insensitively as part of the name before `=`/`:`.
const SECRET_NAMES: &[&str] = &[
    "password",
    "passwort",
    "passwd",
    "kennwort",
    "pwd",
    "secret",
    "geheimnis",
    "token",
    "api_key",
    "apikey",
    "api-key",
    "private_key",
    "access_key",
];

/// A random run at least this long counts as a secret (a Forgejo token is 40 hex digits).
const MIN_RANDOM_LEN: usize = 32;
/// …when it has an unbroken run of letters and digits this long (names have short parts).
const MIN_RANDOM_RUN: usize = 24;

/// `Ok` when `text` holds nothing that looks like a secret, else the first kind found.
///
/// # Errors
/// What kind of secret the text seems to contain.
pub fn check(text: &str) -> Result<(), SecretKind> {
    let upper = text.to_ascii_uppercase();
    if upper.contains("-----BEGIN") && upper.contains("PRIVATE KEY") {
        return Err(SecretKind::PrivateKey);
    }
    for raw in text.split_whitespace() {
        let word = raw.trim_matches(|c: char| {
            matches!(
                c,
                '`' | '"' | '\'' | '(' | ')' | '[' | ']' | ',' | ';' | '.' | '!' | '?'
            )
        });
        check_word(word)?;
    }
    check_assignments(text)
}

fn check_word(word: &str) -> Result<(), SecretKind> {
    if TOKEN_PREFIXES.iter().any(|p| {
        word.strip_prefix(p).is_some_and(|rest| {
            // `sk-` is also ordinary text (`sk-learn`): only a long run counts.
            let min = if *p == "sk-" { 20 } else { 8 };
            rest.len() >= min && rest.chars().all(is_token_char)
        })
    }) {
        return Err(SecretKind::TokenPrefix);
    }
    if is_access_key(word) {
        return Err(SecretKind::AccessKey);
    }
    if word.starts_with("eyJ") && word.matches('.').count() >= 2 && word.len() > 30 {
        return Err(SecretKind::WebToken);
    }
    if let Some((_, rest)) = word.split_once("://")
        && let Some((userinfo, _)) = rest.split('/').next().unwrap_or_default().split_once('@')
        && userinfo.contains(':')
    {
        return Err(SecretKind::UrlPassword);
    }
    if looks_random(word) {
        return Err(SecretKind::RandomString);
    }
    Ok(())
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

fn is_access_key(word: &str) -> bool {
    word.len() == 20
        && (word.starts_with("AKIA") || word.starts_with("ASIA"))
        && word[4..]
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn looks_random(word: &str) -> bool {
    if word.len() < MIN_RANDOM_LEN
        || !word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '=' | '/'))
        || !word.chars().any(|c| c.is_ascii_digit())
        || !word.chars().any(|c| c.is_ascii_alphabetic())
    {
        return false;
    }
    // A path (`~/.config/x/abc`) splits into short parts; base64 keeps long runs.
    let longest = word
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::len)
        .max()
        .unwrap_or(0);
    longest >= MIN_RANDOM_RUN
}

/// `name=value` and `name: value` where the name is a secret's and the value is not a reference
/// (`$VAR`, `<placeholder>`, a path) or plain words.
fn check_assignments(text: &str) -> Result<(), SecretKind> {
    for (at, sep) in text.match_indices(['=', ':']) {
        let before = text[..at].trim_end_matches([' ', '\t']);
        let name_start = before
            .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-')))
            .map_or(0, |i| {
                i + before[i..].chars().next().map_or(1, char::len_utf8)
            });
        let name = before[name_start..].to_lowercase();
        if name.is_empty() || !SECRET_NAMES.iter().any(|n| name.contains(n)) {
            continue;
        }
        let after = &text[at + sep.len()..];
        // `scheme://` is a URL, not an assignment.
        if after.starts_with("//") {
            continue;
        }
        let spaced = after.starts_with([' ', '\t']);
        let value = after
            .trim_start_matches([' ', '\t'])
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim_matches(|c: char| matches!(c, '`' | '"' | '\'' | ',' | ';'))
            .trim_end_matches(['.', ')']);
        if secret_value(value, spaced) {
            return Err(SecretKind::Assignment);
        }
    }
    Ok(())
}

fn secret_value(value: &str, spaced: bool) -> bool {
    if value.is_empty()
        || value.starts_with(['$', '<', '{', '%', '[', '(', '~', '/', '\\', '*'])
        || value.starts_with("./")
        || value.contains('/')
        || value.contains('\\')
    {
        return false;
    }
    if !spaced {
        // `password=hunter2`: anything right after the sign is the value.
        return true;
    }
    // `Password: in the keychain` is prose; a value with digits or symbols is not.
    // `Max tokens: 1200000` is a number, not a secret.
    let len = value.chars().count();
    value.chars().any(char::is_alphabetic)
        && (len >= 16
            || (len >= 6
                && value
                    .chars()
                    .any(|c| c.is_ascii_digit() || !(c.is_alphanumeric() || c == '-'))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_where_secrets_are_kept_pass() {
        for text in [
            "The dev forge token is in the login keychain, service gitoodo-dev-forgejo-token, account forgejo-nas-dev.",
            "Read it with `security find-generic-password -s gitoodo-dev-forgejo-token -a forgejo-nas-dev -w`.",
            "API key: ~/.appstoreconnect/private_keys/AuthKey_<id>.p8",
            "Password: in 1Password, entry \"NAS admin\".",
            "Token: Schlüsselbund, Dienst forge-token",
            "Use GITOODO_TOKEN_<ID> in the command's environment, e.g. TOKEN=$GITOODO_TOKEN",
            "Run tests with sk-learn installed; issue #2071 needs token-efficient entries.",
            "Forge at http://nas.local:3300 and ssh://git@nas.local:2222/owner/repo",
            "Prefer squash merges; rebase on origin/dev first. Max tokens: 1200000",
            "Path: crates/core/src/memory/guard.rs (very-long-but-harmless-name-2071-with-parts)",
        ] {
            assert_eq!(check(text), Ok(()), "{text}");
        }
    }

    #[test]
    fn secrets_are_refused_by_kind() {
        let cases = [
            ("my token ghp_abcdefghijklmnop1234", SecretKind::TokenPrefix),
            ("glpat-abcdefgh12345678", SecretKind::TokenPrefix),
            (
                concat!(
                    "--",
                    "---BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----"
                ),
                SecretKind::PrivateKey,
            ),
            // Split so the repository's own secret scan does not take the fixture for a key.
            (
                concat!("key AKIA", "ABCDEFGHIJKLMNOP here"),
                SecretKind::AccessKey,
            ),
            (
                "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMifQ.abc123def456",
                SecretKind::WebToken,
            ),
            (
                "https://silvio:hunter2@forge.example",
                SecretKind::UrlPassword,
            ),
            ("password=hunter2", SecretKind::Assignment),
            ("API_TOKEN: x8!kq2#Lm", SecretKind::Assignment),
            ("Passwort: Sommer2026!", SecretKind::Assignment),
            (
                "client_secret = abcdefghijklmnopqrst",
                SecretKind::Assignment,
            ),
            (
                "forgejo 0123456789abcdef0123456789abcdef01234567",
                SecretKind::RandomString,
            ),
            (
                "key dGhpcyBpcyBhIHNlY3JldCBrZXkgdmFsdWUxMjM0NQ==",
                SecretKind::RandomString,
            ),
        ];
        for (text, kind) in cases {
            assert_eq!(check(text), Err(kind), "{text}");
        }
    }

    #[test]
    fn descriptions_never_repeat_the_value() {
        let kind = check("password=hunter2").unwrap_err();
        assert!(!kind.describe().contains("hunter2"));
    }
}
