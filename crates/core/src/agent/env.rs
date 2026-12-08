//! The agent child's environment: built from an allowlist, never copied wholesale. API keys and
//! tokens (`ANTHROPIC_API_KEY`, `*_API_KEY`, `*_TOKEN`, forge tokens) cannot get through, so the
//! agent always runs under the user's own login.

use std::ffi::OsString;

/// Variables the CLI needs to find itself, its login and its config, and to reach the network.
const ALLOWED: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "TMP",
    "TEMP",
    "TERM",
    "LANG",
    "LANGUAGE",
    "TZ",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "CLAUDE_CONFIG_DIR",
    // Where Codex and Gemini CLI keep their own login (a folder, not a credential).
    "CODEX_HOME",
    "GEMINI_CLI_HOME",
    // Public CA certificates for a Node-based agent using a private HTTPS endpoint.
    "NODE_EXTRA_CA_CERTS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    // Windows
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "SYSTEMROOT",
    "SystemRoot",
    "COMSPEC",
    "PATHEXT",
    "WINDIR",
];

/// Name fragments that always mean a credential, even for an otherwise allowed name.
const SECRET_SUFFIXES: [&str; 5] = ["_API_KEY", "_TOKEN", "_SECRET", "_PASSWORD", "_AUTH_TOKEN"];

/// Whether `name` may reach the agent.
#[must_use]
pub fn is_allowed(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if SECRET_SUFFIXES.iter().any(|s| upper.ends_with(s)) || upper.contains("TOKEN") {
        return false;
    }
    // Windows preserves spellings like "Path" and "ComSpec" in the environment block.
    let canonical = if cfg!(windows) { upper.as_str() } else { name };
    ALLOWED.contains(&canonical) || canonical.starts_with("LC_")
}

/// The allowlisted subset of `vars`.
pub fn filter<I>(vars: I) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    vars.into_iter()
        .filter(|(name, _)| name.to_str().is_some_and(is_allowed))
        .collect()
}

/// The allowlisted subset of this process's environment.
#[must_use]
pub fn from_process() -> Vec<(OsString, OsString)> {
    filter(std::env::vars_os())
}

/// Clears the command's environment and sets only the allowlisted variables.
pub fn apply(command: &mut tokio::process::Command, vars: Vec<(OsString, OsString)>) {
    command.env_clear();
    command.envs(vars.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str())));
}

/// The character set an agent's terminal needs when the environment names none in UTF-8: the
/// variable and value to add, or `None` when the locale already is UTF-8 (`get` reads the
/// child's environment). An app started from the Dock, a login item or the service manager has
/// no `LANG`; programs then read and write text in the system's legacy encoding, and on macOS
/// `pbcopy`, which agents use to copy a selection, stores UTF-8 as Mac Roman: `─` arrives as
/// `‚îÄ` when pasted. Only the character type is set, so messages, dates and sorting stay as the
/// user has them; an explicit `LC_ALL` other than UTF-8 overrides every category and is left as
/// the user's choice.
#[must_use]
pub fn utf8_ctype(get: impl Fn(&str) -> Option<String>) -> Option<(&'static str, &'static str)> {
    let set = |name: &str| get(name).filter(|v| !v.is_empty());
    let all = set("LC_ALL");
    let effective = all
        .clone()
        .or_else(|| set("LC_CTYPE"))
        .or_else(|| set("LANG"));
    if effective.is_some_and(|v| is_utf8(&v)) || all.is_some() {
        return None;
    }
    // macOS knows the plain `UTF-8` character type (its own terminal sets it); glibc and musl
    // know `C.UTF-8`.
    Some((
        "LC_CTYPE",
        if cfg!(target_os = "macos") {
            "UTF-8"
        } else {
            "C.UTF-8"
        },
    ))
}

fn is_utf8(locale: &str) -> bool {
    let lower = locale.to_ascii_lowercase();
    lower.contains("utf-8") || lower.contains("utf8")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctype(vars: &[(&str, &str)]) -> Option<(&'static str, &'static str)> {
        utf8_ctype(|name| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn a_missing_or_legacy_locale_gets_a_utf8_character_type() {
        let utf8 = if cfg!(target_os = "macos") {
            "UTF-8"
        } else {
            "C.UTF-8"
        };
        assert_eq!(ctype(&[]), Some(("LC_CTYPE", utf8)));
        assert_eq!(ctype(&[("LANG", "")]), Some(("LC_CTYPE", utf8)));
        assert_eq!(ctype(&[("LANG", "C")]), Some(("LC_CTYPE", utf8)));
        assert_eq!(
            ctype(&[("LANG", "de_DE.ISO8859-1")]),
            Some(("LC_CTYPE", utf8))
        );
        assert_eq!(
            ctype(&[("LANG", "de_DE.UTF-8"), ("LC_CTYPE", "C")]),
            Some(("LC_CTYPE", utf8))
        );
    }

    #[test]
    fn a_utf8_locale_or_an_explicit_override_stays() {
        assert_eq!(ctype(&[("LANG", "de_DE.UTF-8")]), None);
        assert_eq!(ctype(&[("LANG", "C"), ("LC_CTYPE", "en_US.utf8")]), None);
        assert_eq!(ctype(&[("LC_ALL", "C.UTF-8")]), None);
        assert_eq!(ctype(&[("LC_ALL", "C")]), None);
    }
}
