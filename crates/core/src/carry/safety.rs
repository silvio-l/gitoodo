//! What may travel as a file ([`check`]): a regular text file inside the home folder, below
//! [`super::MAX_FILE`], whose name and content do not look like a credential. The content check
//! looks for literal credentials only ([`secret_content`]); a reference such as `$FORGEJO_TOKEN`
//! is no credential, it is what [`super::credentials`] carries apart.

use super::SkipReason;
use std::path::{Path, PathBuf};

/// Whether a file may hold a secret or local data by its name. Exact names and key or store
/// formats always; words like "secret" or "token" only in configuration and data files, so
/// source such as `tokenizer.rs` or `password_reset.tsx` passes. Shared with the `WIP:` commit
/// of a leftover worktree.
#[must_use]
pub fn secret_name(path: &str) -> bool {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    let config = name.rsplit_once('.').is_none()
        || [
            "json",
            "yaml",
            "yml",
            "toml",
            "ini",
            "conf",
            "cfg",
            "txt",
            "env",
            "properties",
            "xml",
            "plist",
        ]
        .contains(&ext);
    name.starts_with(".env")
        || ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"]
            .iter()
            .any(|key| name.starts_with(key))
        || [
            ".netrc",
            ".npmrc",
            ".pypirc",
            ".git-credentials",
            ".htpasswd",
            ".pgpass",
            "credentials.json",
        ]
        .contains(&name.as_str())
        || [
            "pem", "key", "p12", "pfx", "jks", "keystore", "kdbx", "gpg", "ovpn", "tfstate",
        ]
        .contains(&ext)
        || (config
            && [
                "secret",
                "credential",
                "password",
                "passwd",
                "token",
                "private",
            ]
            .iter()
            .any(|word| name.contains(word)))
}

/// The agents' own sign-in files and env files, never carried as files: Claude Code's
/// `.credentials.json`, Codex's `auth.json`, Gemini CLI's `oauth_creds.json` and
/// `google_accounts.json`, and any `*.env`.
#[must_use]
pub fn credential_store_name(path: &str) -> bool {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    secret_name(&name)
        || [
            ".credentials.json",
            "auth.json",
            "oauth_creds.json",
            "google_accounts.json",
        ]
        .contains(&name.as_str())
        || name.ends_with(".env")
}

/// Whether a path lies in the ssh folder (`.ssh/…`), whose keys stay on this computer.
#[must_use]
pub fn ssh_path(rel: &str) -> bool {
    rel == ".ssh" || rel.starts_with(".ssh/")
}

/// Whether a variable name is a credential's: it ends in or contains `TOKEN`, `SECRET`,
/// `PASSWORD`, `PASSWD`, `API_KEY`, `APIKEY`, `PRIVATE_KEY` or ends in `_KEY`/`_PAT`.
#[must_use]
pub fn secret_var(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
    ]
    .iter()
    .any(|w| upper.contains(w))
        || upper.ends_with("_KEY")
        || upper.ends_with("_PAT")
}

/// Prefixes of forge, agent and cloud tokens (as in the log redaction).
const TOKEN_PREFIXES: &[&str] = &[
    "sk-ant-",
    "sk-",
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
    "AIza",
    "xox",
    "AKIA",
];

/// Whether a text holds a credential literally: a private key block, a word with a known token
/// prefix, URL user info with a password, a long mixed run of letters and digits (not a plain
/// hex hash), a literal after `Bearer`/`token`, or a literal value assigned to a variable named
/// like a credential ([`secret_var`]). References (`$NAME`, `$(cmd)`) are never a credential:
/// a script that sends `Authorization: token $FORGEJO_TOKEN` holds none.
#[must_use]
pub fn secret_content(text: &str) -> bool {
    if text.contains("-----BEGIN") && text.contains("PRIVATE KEY") {
        return true;
    }
    for line in text.lines() {
        if let Some((name, value)) = assignment(line)
            && secret_var(name)
            && literal(value)
        {
            return true;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        for (i, word) in words.iter().enumerate() {
            let bare =
                word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
            if TOKEN_PREFIXES
                .iter()
                .any(|p| bare.starts_with(p) && bare.len() >= p.len() + 16 && !bare.contains('$'))
            {
                return true;
            }
            if userinfo_password(word) || mixed_run(bare) {
                return true;
            }
            let scheme = word
                .trim_matches(|c: char| !c.is_ascii_alphabetic())
                .to_ascii_lowercase();
            if (scheme == "bearer" || scheme == "token")
                && let Some(next) = words.get(i + 1)
            {
                let value = next.trim_matches(|c: char| c == '"' || c == '\'' || c == ',');
                if value.len() >= 20
                    && !value.contains('$')
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_.=+/".contains(c))
                    && value.chars().any(|c| c.is_ascii_digit())
                {
                    return true;
                }
            }
        }
    }
    false
}

/// `scheme://user:password@host` with a literal password.
fn userinfo_password(word: &str) -> bool {
    let Some((_, rest)) = word.split_once("://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or(rest);
    let Some((info, _)) = host.rsplit_once('@') else {
        return false;
    };
    info.split_once(':')
        .is_some_and(|(_, pass)| !pass.is_empty() && !pass.starts_with('$'))
}

/// A run of at least 32 letters, digits, `_` and `-` with upper and lower case letters and
/// digits: the shape of a random token. Plain hex (hashes, commit ids) is not one.
fn mixed_run(bare: &str) -> bool {
    bare.len() >= 32
        && bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && bare.chars().any(|c| c.is_ascii_digit())
        && bare.chars().any(|c| c.is_ascii_uppercase())
        && bare.chars().any(|c| c.is_ascii_lowercase())
        && !bare.contains("__")
}

/// `NAME=value` or `export NAME=value` (also `NAME: value` in YAML-like files).
pub(crate) fn assignment(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    let at = line.find(['=', ':'])?;
    let (name, rest) = line.split_at(at);
    let name = name.trim();
    let valid = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit());
    valid.then(|| (name, rest[1..].trim()))
}

/// A literal credential value: at least 8 characters once quotes are gone, not a reference to
/// another variable or a command substitution.
fn literal(value: &str) -> bool {
    let bare = value.trim_matches(|c| c == '"' || c == '\'');
    bare.chars().count() >= 8
        && !bare.starts_with('$')
        && !bare.starts_with('`')
        && !bare.contains("$(")
        && !bare.contains(' ')
}

/// Whether bytes are text: valid UTF-8 without NUL.
#[must_use]
pub fn is_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

/// A file that may be carried: its real path (symbolic links resolved) and content.
#[derive(Debug, Clone)]
pub struct Checked {
    pub real: PathBuf,
    pub content: Vec<u8>,
    pub exec: bool,
}

/// Checks one file for carrying ([`secret_name`], [`credential_store_name`], the size cap,
/// [`is_text`], [`secret_content`], inside `home` after resolving links).
///
/// # Errors
/// Why it is not carried.
pub fn check(path: &Path, home: &Path) -> Result<Checked, SkipReason> {
    let shown = path.to_string_lossy();
    if credential_store_name(&shown) {
        return Err(SkipReason::Secret);
    }
    let real = std::fs::canonicalize(path).map_err(|_| SkipReason::Unreadable)?;
    let real_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    if !real.starts_with(&real_home) {
        return Err(SkipReason::OutsideHome);
    }
    if credential_store_name(&real.to_string_lossy()) {
        return Err(SkipReason::Secret);
    }
    let meta = std::fs::metadata(&real).map_err(|_| SkipReason::Unreadable)?;
    if !meta.is_file() {
        return Err(SkipReason::Unreadable);
    }
    if meta.len() > super::MAX_FILE {
        return Err(SkipReason::TooLarge);
    }
    let content = std::fs::read(&real).map_err(|_| SkipReason::Unreadable)?;
    if !is_text(&content) {
        return Err(SkipReason::Binary);
    }
    let text = String::from_utf8_lossy(&content);
    if secret_content(&text) {
        return Err(SkipReason::Secret);
    }
    Ok(Checked {
        exec: executable(&meta) || text.starts_with("#!"),
        real,
        content,
    })
}

#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_meta: &std::fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_contents_of_credentials_are_recognised() {
        for name in [
            ".env",
            "claude-code.env",
            "auth.json",
            ".credentials.json",
            "id_ed25519",
            "deploy.pem",
            "api-token.txt",
        ] {
            assert!(credential_store_name(name), "{name}");
        }
        for name in ["pre-commit", "labctl", "tokenizer.rs", "py.sh"] {
            assert!(!credential_store_name(name), "{name}");
        }
        // Fixtures split so secret scanners see no literal credential.
        assert!(secret_content(concat!(
            "export FORGEJO_TOKEN=",
            "0123456789abcdef\n"
        )));
        assert!(secret_content(concat!(
            "curl -H 'Authorization: Bear",
            "er abcdefghij0123456789xyz'"
        )));
        assert!(secret_content(
            "url=https://me:hunter22@forge.example/x.git"
        ));
        assert!(secret_content("x ghp_0123456789abcdefghijABCDEF y"));
        assert!(!secret_content(
            "sha=3f786850e387550fdab836ed7e6dc881de23001b3f786850e387550f"
        ));
        assert!(secret_content(concat!(
            "--",
            "---BEGIN OPENSSH PRIVATE KEY-----\nabc"
        )));
        assert!(!secret_content(
            "#!/bin/sh\n. \"$HOME/.config/x.env\"\ncurl -H \"Authorization: token $FORGEJO_TOKEN\" x\n"
        ));
        assert!(!secret_content("TOKEN_FILE=\"$HOME/x\"\n"));
        assert!(secret_var("FORGEJO_CLAUDE_TOKEN"));
        assert!(secret_var("OPENAI_API_KEY"));
        assert!(!secret_var("FORGEJO_URL"));
    }
}
