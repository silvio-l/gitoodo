//! The `gitoodo` program in a worker's hook and status-line commands. The machine that starts the
//! worker names its own program: a worker on a worker machine (satellite) must not call the main
//! host's path, which does not exist there. The main host sends [`OWN_CLI`] in place of the
//! program; the starting host puts in its own ([`with_own_cli`]).
//!
//! The shell that runs a hook command differs by agent and system. Claude Code runs it with a
//! POSIX shell everywhere (Git Bash on Windows), so [`shell_word`] quotes the program for that.
//! Codex on Windows runs it with PowerShell (`codex-cli 0.162.1`, checked on a Windows worker
//! machine), where a quoted path followed by words is a parse error and the hook exits with 1;
//! [`codex_word`] spells the program for the system the worker runs on.

use std::path::Path;

/// Stands for the starting host's `gitoodo` program in the hook settings of a worker another
/// machine starts. Plain ASCII without quotes or backslashes, so it reads the same inside a JSON
/// and a TOML string.
pub const OWN_CLI: &str = "@gitoodo-cli@";

/// `program` as one word for the shell an agent runs its hook commands in: single quotes, a `'`
/// inside as `'\''`. Agents run hook commands with a POSIX shell, on Windows with Git Bash, where
/// backslashes and spaces inside single quotes stay as they are. A running binary replaced on
/// Linux reads as `<path> (deleted)`; the suffix is dropped, the path then names the new build.
#[must_use]
pub fn shell_word(program: &Path) -> String {
    let text = program.display().to_string();
    let text = text.strip_suffix(" (deleted)").unwrap_or(&text);
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The hook program of this process: [`shell_word`] of its own executable, the bare `gitoodo`
/// when that cannot be read.
#[must_use]
pub fn own_program() -> String {
    std::env::current_exe().map_or_else(|_| "gitoodo".to_owned(), |p| shell_word(&p))
}

/// The program as Codex's hook shell on this system takes it ([`codex_word_on`]).
#[must_use]
pub fn codex_word(program: &Path) -> String {
    codex_word_on(program, cfg!(windows))
}

/// The program as Codex's hook shell takes it. On Windows (`windows`), where Codex runs hook
/// commands with PowerShell: a plain path (letters, digits, `\ / : . _ -`, no blank) as it is,
/// which `cmd.exe` reads the same; any other path through PowerShell's call operator
/// (`& '<path>'`, a `'` inside doubled). Elsewhere the POSIX [`shell_word`].
#[must_use]
pub fn codex_word_on(program: &Path, windows: bool) -> String {
    if !windows {
        return shell_word(program);
    }
    let text = program.display().to_string();
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '\\' | '/' | ':' | '.' | '_' | '-'));
    if plain {
        text
    } else {
        format!("& '{}'", text.replace('\'', "''"))
    }
}

/// The `gitoodo` program per hook shell: Claude Code's ([`shell_word`]) and Codex's
/// ([`codex_word`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programs {
    pub claude: String,
    pub codex: String,
}

/// The programs of this process for the hook commands: its own executable as [`shell_word`]
/// and [`codex_word`], the bare `gitoodo` when that cannot be read.
#[must_use]
pub fn own_programs() -> Programs {
    match std::env::current_exe() {
        Ok(path) => Programs {
            claude: shell_word(&path),
            codex: codex_word(&path),
        },
        Err(_) => Programs {
            claude: "gitoodo".to_owned(),
            codex: "gitoodo".to_owned(),
        },
    }
}

/// `args` with [`OWN_CLI`] replaced by this host's program where the hook commands are: the
/// value after `--settings` (Claude Code, JSON) gets `programs.claude`, the `-c hooks.…` values
/// (Codex, TOML) get `programs.codex`. The replacement is escaped as a string of both. The
/// prompt and every other argument stay as they are, even when they contain the placeholder.
#[must_use]
pub fn with_own_cli(args: &[String], programs: &Programs) -> Vec<String> {
    let claude = escape(&programs.claude);
    let codex = escape(&programs.codex);
    let mut out = Vec::with_capacity(args.len());
    let mut previous: Option<&str> = None;
    for arg in args {
        let program = match previous {
            Some("--settings") => Some(&claude),
            Some("-c") if arg.starts_with("hooks.") => Some(&codex),
            _ => None,
        };
        out.push(match program {
            Some(program) if arg.contains(OWN_CLI) => arg.replace(OWN_CLI, program),
            _ => arg.clone(),
        });
        previous = Some(arg.as_str());
    }
    out
}

/// `text` escaped for the inside of a JSON or TOML basic string (both read `\\`, `\"` and
/// `\uXXXX`).
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_one_shell_word() {
        assert_eq!(
            shell_word(Path::new("/Users/me/.local/bin/gitoodo")),
            "'/Users/me/.local/bin/gitoodo'"
        );
        assert_eq!(
            shell_word(Path::new("/opt/it's here/gitoodo")),
            r"'/opt/it'\''s here/gitoodo'"
        );
        assert_eq!(
            shell_word(Path::new("/home/me/.local/bin/gitoodo (deleted)")),
            "'/home/me/.local/bin/gitoodo'"
        );
        // A Windows path with spaces stays one word in Git Bash.
        assert_eq!(
            shell_word(Path::new(r"C:\Users\Jane Doe\.local\bin\gitoodo.exe")),
            r"'C:\Users\Jane Doe\.local\bin\gitoodo.exe'"
        );
    }

    #[test]
    fn the_starting_host_puts_in_its_own_program_only_where_the_hooks_are() {
        let settings = serde_json::json!({
            "statusLine": {"type": "command", "command": format!("{OWN_CLI} hook status-line")},
            "hooks": {"Stop": [{"hooks": [{"type": "command", "command": format!("{OWN_CLI} hook stop")}]}]},
        })
        .to_string();
        let codex =
            format!(r#"hooks.Stop=[{{hooks=[{{type="command",command="{OWN_CLI} hook stop"}}]}}]"#);
        let args: Vec<String> = [
            "--settings",
            &settings,
            "-c",
            &codex,
            "-c",
            "features.x=false",
            "--",
            &format!("prompt mentions {OWN_CLI}"),
        ]
        .map(str::to_owned)
        .to_vec();
        let path = Path::new(r#"C:\Users\Jane "J" Doe\.local\bin\gitoodo.exe"#);
        let programs = Programs {
            claude: shell_word(path),
            codex: codex_word_on(path, true),
        };
        let out = with_own_cli(&args, &programs);

        let parsed: serde_json::Value = serde_json::from_str(&out[1]).unwrap();
        let expected = |program: &str, event: &str| format!("{program} hook {event}");
        assert_eq!(
            parsed["statusLine"]["command"],
            expected(&programs.claude, "status-line")
        );
        assert_eq!(
            parsed["hooks"]["Stop"][0]["hooks"][0]["command"],
            expected(&programs.claude, "stop")
        );
        // Codex's hook gets the program as its own hook shell takes it.
        let toml_value = out[3].strip_prefix("hooks.Stop=").unwrap();
        let table: toml::Table = toml::from_str(&format!("v = {toml_value}")).unwrap();
        assert_eq!(
            table["v"][0]["hooks"][0]["command"].as_str().unwrap(),
            expected(
                r#"& 'C:\Users\Jane "J" Doe\.local\bin\gitoodo.exe'"#,
                "stop"
            )
        );
        // Everything else, the prompt included, is left alone.
        assert_eq!(out[5], "features.x=false");
        assert_eq!(out[7], args[7]);
        assert!(!out[..7].iter().any(|a| a.contains(OWN_CLI)));
        // Arguments without the placeholder (a local worker's) pass unchanged.
        let local = vec!["--settings".to_owned(), "{\"a\":1}".to_owned()];
        assert_eq!(with_own_cli(&local, &programs), local);
    }

    /// The hooks of a Codex worker on a Windows machine exited with 1: Codex runs hook commands
    /// with PowerShell there, where `'C:\…\gitoodo.exe' hook activity` is a string followed by
    /// stray words. A plain path goes as it is, any other through the call operator.
    #[test]
    fn codex_on_windows_gets_a_program_its_powershell_runs() {
        assert_eq!(
            codex_word_on(Path::new(r"C:\Users\jane\.local\bin\gitoodo.exe"), true),
            r"C:\Users\jane\.local\bin\gitoodo.exe"
        );
        assert_eq!(
            codex_word_on(Path::new(r"C:\Users\Jane Doe\.local\bin\gitoodo.exe"), true),
            r"& 'C:\Users\Jane Doe\.local\bin\gitoodo.exe'"
        );
        assert_eq!(
            codex_word_on(Path::new(r"C:\Users\O'Neil\bin\gitoodo.exe"), true),
            r"& 'C:\Users\O''Neil\bin\gitoodo.exe'"
        );
        // Elsewhere Codex runs its hooks with a POSIX shell, like Claude Code.
        assert_eq!(
            codex_word_on(Path::new("/Users/me/.local/bin/gitoodo"), false),
            "'/Users/me/.local/bin/gitoodo'"
        );
    }
}
